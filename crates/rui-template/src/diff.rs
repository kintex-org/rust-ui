//! Comparison of baseline and edited source files.

use std::collections::HashSet;

use crate::model::{
    AttributeModel, DynamicExpr, ElementKind, ElementModel, ForHeader, NestedMacro, NormToken,
    ParsedSource, ShowHeader, TemplateNode, ViewTemplate, is_static_element, macro_kind,
    parse_source, static_element_spec,
};
use crate::types::{
    ChildAddress, ChildList, ClassMacroKind, ClassMacroModel, DiffOutcome, MacroKind, ParentAnchor,
    Patch, RebuildReason, SourcePosition, StaticAttrValue, StaticElementSpec,
};

/// Compares two versions of a Rust source file and returns hot-reload patches.
///
/// The comparison is stateless and always relative to the baseline of the last
/// build. Formatting, comments, and moved lines outside and inside templates do
/// not produce changes. If an edit cannot be expressed by patches, the result
/// is [`DiffOutcome::RebuildRequired`] with a reason, a source position, and
/// any patches that would still work on their own. Undoing an edit back to the
/// baseline returns [`DiffOutcome::Unchanged`] and restores the original state.
/// Syntax errors in the edited file yield [`DiffOutcome::SyntaxError`].
///
/// # Example
///
/// ```
/// use rui_template::{DiffOutcome, Patch, diff_source};
/// let baseline = "fn app() { let _ = view! { <div class=\"flex\" /> }; }";
/// let current = "fn app() { let _ = view! { <div class=\"grid\" /> }; }";
/// match diff_source(baseline, current) {
///     DiffOutcome::Patches(patches) => assert!(matches!(patches[0], Patch::Class { .. })),
///     other => panic!("unexpected outcome: {other:?}"),
/// }
/// ```
pub fn diff_source(baseline: &str, current: &str) -> DiffOutcome {
    let baseline_parsed = match parse_source(baseline) {
        Ok(parsed) => parsed,
        Err(error) => return DiffOutcome::SyntaxError(error),
    };
    let current_parsed = match parse_source(current) {
        Ok(parsed) => parsed,
        Err(error) => return DiffOutcome::SyntaxError(error),
    };
    if baseline_parsed.skeleton_equal(&current_parsed) && baseline_parsed.roots.is_empty() {
        return DiffOutcome::Unchanged;
    }
    let mut acc = Accum::default();
    if let Some((token, location)) =
        first_skeleton_difference(&baseline_parsed.skeleton, &current_parsed.skeleton)
    {
        let message = if is_macro_marker(&token) {
            "the sequence of view!, tw!, or variants! invocations changed".to_string()
        } else {
            format!("Rust code outside templates changed near token '{token}'")
        };
        acc.rebuild(message, location);
    }
    let keys_match = root_keys(&baseline_parsed) == root_keys(&current_parsed);
    if keys_match {
        for (base_root, cur_root) in baseline_parsed.roots.iter().zip(&current_parsed.roots) {
            diff_macro(&base_root.model, &cur_root.model, &mut acc);
        }
    } else if acc.rebuild.is_none() {
        let location = first_root_difference_location(&baseline_parsed, &current_parsed);
        acc.rebuild(
            "the sequence of view!, tw!, or variants! invocations changed".to_string(),
            location,
        );
    }
    acc.finish()
}

impl ParsedSource {
    fn skeleton_equal(&self, other: &ParsedSource) -> bool {
        self.skeleton.len() == other.skeleton.len()
            && self
                .skeleton
                .iter()
                .zip(&other.skeleton)
                .all(|(left, right)| left.text == right.text)
    }
}

fn root_keys(parsed: &ParsedSource) -> Vec<(String, MacroKind)> {
    parsed
        .roots
        .iter()
        .map(|root| (root.path.clone(), macro_kind(&root.model)))
        .collect()
}

fn first_root_difference_location(base: &ParsedSource, cur: &ParsedSource) -> SourcePosition {
    for (index, base_root) in base.roots.iter().enumerate() {
        match cur.roots.get(index) {
            Some(cur_root) if root_keys_match_one(base_root, cur_root) => continue,
            Some(_) => {
                return cur.roots.get(index).map(macro_position).unwrap_or(
                    cur.skeleton
                        .first()
                        .map(|token| token.pos)
                        .unwrap_or(SourcePosition::new(1, 1)),
                );
            }
            None => return macro_position(base_root),
        }
    }
    cur.roots
        .first()
        .map(macro_position)
        .unwrap_or(SourcePosition::new(1, 1))
}

fn root_keys_match_one(base: &crate::model::RootMacro, cur: &crate::model::RootMacro) -> bool {
    base.path == cur.path && macro_kind(&base.model) == macro_kind(&cur.model)
}

fn macro_position(root: &crate::model::RootMacro) -> SourcePosition {
    match &root.model {
        NestedMacro::View(view) => view.location,
        NestedMacro::Class(class) => class.invocation,
    }
}

fn is_macro_marker(token: &str) -> bool {
    token.ends_with("!<view>") || token.ends_with("!<tw>") || token.ends_with("!<variants>")
}

fn first_skeleton_difference(
    baseline: &[NormToken],
    current: &[NormToken],
) -> Option<(String, SourcePosition)> {
    let mut index = 0;
    while index < baseline.len()
        && index < current.len()
        && baseline[index].text == current[index].text
    {
        index += 1;
    }
    if index == baseline.len() && index == current.len() {
        None
    } else if index < current.len() {
        Some((current[index].text.clone(), current[index].pos))
    } else {
        Some((baseline[index].text.clone(), baseline[index].pos))
    }
}

#[derive(Default)]
struct Accum {
    values: Vec<Patch>,
    structure: Vec<Patch>,
    rebuild: Option<RebuildReason>,
}

impl Accum {
    fn rebuild(&mut self, message: impl Into<String>, location: SourcePosition) {
        if self.rebuild.is_none() {
            self.rebuild = Some(RebuildReason {
                message: message.into(),
                location,
            });
        }
    }

    fn value(&mut self, patch: Patch) {
        self.values.push(patch);
    }

    fn structural(&mut self, patch: Patch) {
        self.structure.push(patch);
    }

    fn finish(self) -> DiffOutcome {
        let patches: Vec<Patch> = self.values.into_iter().chain(self.structure).collect();
        match self.rebuild {
            Some(reason) => DiffOutcome::RebuildRequired { reason, patches },
            None if patches.is_empty() => DiffOutcome::Unchanged,
            None => DiffOutcome::Patches(patches),
        }
    }
}

fn diff_macro(baseline: &NestedMacro, current: &NestedMacro, acc: &mut Accum) {
    match (baseline, current) {
        (NestedMacro::View(base_view), NestedMacro::View(cur_view)) => {
            diff_view_template(base_view, cur_view, acc);
        }
        (NestedMacro::Class(base_class), NestedMacro::Class(cur_class)) => {
            diff_class_macro(base_class, cur_class, acc);
        }
        _ => {
            let location = match current {
                NestedMacro::View(view) => view.location,
                NestedMacro::Class(class) => class.invocation,
            };
            acc.rebuild("macro kind changed", location);
        }
    }
}

fn diff_class_macro(base: &ClassMacroModel, current: &ClassMacroModel, acc: &mut Accum) {
    if base.kind != current.kind {
        acc.rebuild("class macro kind changed", current.invocation);
        return;
    }
    if base.signature != current.signature {
        acc.rebuild(
            format!(
                "structure of {}! changed",
                match base.kind {
                    ClassMacroKind::Tw => "tw",
                    ClassMacroKind::Variants => "variants",
                }
            ),
            current.invocation,
        );
        return;
    }
    if base.literals.len() != current.literals.len() {
        acc.rebuild("class literal count changed", current.invocation);
        return;
    }
    for (base_lit, cur_lit) in base.literals.iter().zip(&current.literals) {
        if base_lit.key != cur_lit.key {
            acc.rebuild("class literal structure changed", current.invocation);
            return;
        }
        if base_lit.value != cur_lit.value {
            acc.value(Patch::ClassText {
                kind: base.kind,
                invocation: base.invocation,
                literal_index: base_lit.index,
                key: base_lit.key.clone(),
                old: base_lit.value.clone(),
                new: cur_lit.value.clone(),
            });
        }
    }
}

fn diff_view_template(base: &ViewTemplate, current: &ViewTemplate, acc: &mut Accum) {
    match (&base.root, &current.root) {
        (TemplateNode::Element(base_element), TemplateNode::Element(cur_element)) => {
            diff_element(base_element, cur_element, acc);
        }
        (
            TemplateNode::Fragment {
                children: base_children,
            },
            TemplateNode::Fragment {
                children: cur_children,
            },
        ) => {
            let list = ChildList {
                anchor: ParentAnchor::Template {
                    baseline: base.location,
                },
                path: Vec::new(),
            };
            diff_children_list(base_children, cur_children, &list, current.location, acc);
        }
        (TemplateNode::Text(base_text), TemplateNode::Text(cur_text)) => {
            if base_text != cur_text {
                acc.value(Patch::Text {
                    target: ChildAddress {
                        parent: ChildList {
                            anchor: ParentAnchor::Template {
                                baseline: base.location,
                            },
                            path: Vec::new(),
                        },
                        child_index: 0,
                    },
                    old: Some(base_text.clone()),
                    new: Some(cur_text.clone()),
                });
            }
        }
        (TemplateNode::Expr(base_expr), TemplateNode::Expr(cur_expr)) => {
            diff_dynamic(base_expr, cur_expr, "root expression", acc);
        }
        (
            TemplateNode::For {
                header: base_header,
                children: base_children,
            },
            TemplateNode::For {
                header: cur_header,
                children: cur_children,
            },
        ) => {
            let list = ChildList {
                anchor: ParentAnchor::Template {
                    baseline: base.location,
                },
                path: vec![0],
            };
            if diff_for_header(base_header, cur_header, acc) {
                diff_children_list(base_children, cur_children, &list, current.location, acc);
            }
        }
        (
            TemplateNode::Show {
                header: base_header,
                children: base_children,
            },
            TemplateNode::Show {
                header: cur_header,
                children: cur_children,
            },
        ) => {
            let list = ChildList {
                anchor: ParentAnchor::Template {
                    baseline: base.location,
                },
                path: vec![0],
            };
            if diff_show_header(base_header, cur_header, acc) {
                diff_children_list(base_children, cur_children, &list, current.location, acc);
            }
        }
        _ => {
            let location = node_location(&current.root, current.location);
            acc.rebuild("template root changed", location);
        }
    }
}

fn node_location(node: &TemplateNode, fallback: SourcePosition) -> SourcePosition {
    match node {
        TemplateNode::Element(element) => element.location,
        TemplateNode::Expr(expr) => expr.location,
        TemplateNode::For { header, .. } => header.each.location,
        TemplateNode::Show { header, .. } => header.when.location,
        TemplateNode::Fragment { .. } | TemplateNode::Text(_) => fallback,
    }
}

fn diff_for_header(base: &ForHeader, current: &ForHeader, acc: &mut Accum) -> bool {
    let mut ok = diff_dynamic(&base.each, &current.each, "For each expression", acc);
    ok &= match (&base.key, &current.key) {
        (None, None) => true,
        (Some(base_key), Some(cur_key)) => {
            diff_dynamic(base_key, cur_key, "For key expression", acc)
        }
        (Some(_), None) => {
            acc.rebuild("For key expression removed", current.each.location);
            false
        }
        (None, Some(cur_key)) => {
            acc.rebuild("For key expression added", cur_key.location);
            false
        }
    };
    ok &= match (&base.children_closure, &current.children_closure) {
        (None, None) => true,
        (Some(base_closure), Some(cur_closure)) => {
            diff_dynamic(base_closure, cur_closure, "For children closure", acc)
        }
        (Some(_), None) => {
            acc.rebuild("For children closure removed", current.each.location);
            false
        }
        (None, Some(cur_closure)) => {
            acc.rebuild("For children closure added", cur_closure.location);
            false
        }
    };
    ok
}

fn diff_show_header(base: &ShowHeader, current: &ShowHeader, acc: &mut Accum) -> bool {
    let mut ok = diff_dynamic(&base.when, &current.when, "Show when expression", acc);
    ok &= match (&base.fallback, &current.fallback) {
        (None, None) => true,
        (Some(base_fb), Some(cur_fb)) => {
            diff_dynamic(base_fb, cur_fb, "Show fallback expression", acc)
        }
        (Some(_), None) => {
            acc.rebuild("Show fallback removed", current.when.location);
            false
        }
        (None, Some(cur_fb)) => {
            acc.rebuild("Show fallback added", cur_fb.location);
            false
        }
    };
    ok
}

fn diff_dynamic(base: &DynamicExpr, current: &DynamicExpr, what: &str, acc: &mut Accum) -> bool {
    if base.source != current.source {
        acc.rebuild(format!("{what} changed"), current.location);
        return false;
    }
    if base.nested_macros.len() != current.nested_macros.len() {
        acc.rebuild(format!("{what} changed"), current.location);
        return false;
    }
    for (base_nested, cur_nested) in base.nested_macros.iter().zip(&current.nested_macros) {
        diff_macro(base_nested, cur_nested, acc);
    }
    true
}

fn diff_element(base: &ElementModel, current: &ElementModel, acc: &mut Accum) {
    let compatible = match (&base.kind, &current.kind) {
        (ElementKind::Intrinsic { name: a }, ElementKind::Intrinsic { name: b }) => a == b,
        (ElementKind::Component { name: a }, ElementKind::Component { name: b }) => a == b,
        _ => false,
    };
    if !compatible {
        acc.rebuild("element or component tag changed", current.location);
        return;
    }
    let is_component = matches!(base.kind, ElementKind::Component { .. });
    diff_attributes(base, current, is_component, acc);
    let child_list = ChildList {
        anchor: ParentAnchor::Element {
            baseline: base.location,
        },
        path: Vec::new(),
    };
    diff_children_list(
        &base.children,
        &current.children,
        &child_list,
        current.location,
        acc,
    );
}

fn diff_attributes(
    base: &ElementModel,
    current: &ElementModel,
    is_component: bool,
    acc: &mut Accum,
) {
    let base_invalid: Vec<&str> = base
        .attributes
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::Invalid { name } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let cur_invalid: Vec<&str> = current
        .attributes
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::Invalid { name } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    if !base_invalid.is_empty() || !cur_invalid.is_empty() {
        if base.attributes == current.attributes {
            return;
        }
        acc.rebuild("attribute is missing a required value", current.location);
        return;
    }

    let base_classes = collect_classes(&base.attributes);
    let cur_classes = collect_classes(&current.attributes);
    if base_classes.len() > 1 || cur_classes.len() > 1 {
        if base_classes != cur_classes {
            acc.rebuild("multiple class attributes changed", current.location);
        } else {
            let base_dynamic = collect_dynamic_classes(&base.attributes);
            let cur_dynamic = collect_dynamic_classes(&current.attributes);
            for (base_expr, cur_expr) in base_dynamic.iter().zip(&cur_dynamic) {
                let _ = diff_dynamic(base_expr, cur_expr, "class expression", acc);
            }
        }
    } else {
        diff_single_class(&base_classes, &cur_classes, base, current, acc);
    }

    let base_conditionals = collect_conditionals(&base.attributes);
    let cur_conditionals = collect_conditionals(&current.attributes);
    if base_conditionals.len() != cur_conditionals.len() {
        acc.rebuild(
            "conditional class entries added or removed",
            current.location,
        );
    } else if condition_sources_unique(&base_conditionals)
        && condition_sources_unique(&cur_conditionals)
    {
        for ((base_name, base_cond), (cur_name, cur_cond)) in
            base_conditionals.iter().zip(&cur_conditionals)
        {
            let same_source = base_cond.source == cur_cond.source;
            if same_source {
                let _ = diff_dynamic(base_cond, cur_cond, "conditional class condition", acc);
                if base_name != cur_name {
                    acc.value(Patch::ConditionalClass {
                        target: base.location,
                        condition: base_cond.source.clone(),
                        old: base_name.to_string(),
                        new: cur_name.to_string(),
                    });
                }
            } else {
                let _ = diff_dynamic(base_cond, cur_cond, "conditional class condition", acc);
            }
        }
    } else {
        let same = base_conditionals.iter().zip(&cur_conditionals).all(
            |((base_name, base_cond), (cur_name, cur_cond))| {
                base_name == cur_name && base_cond.source == cur_cond.source
            },
        );
        if !same {
            acc.rebuild(
                "duplicate conditional class entries changed",
                current.location,
            );
        } else {
            for ((_, base_cond), (_, cur_cond)) in base_conditionals.iter().zip(&cur_conditionals) {
                let _ = diff_dynamic(base_cond, cur_cond, "conditional class condition", acc);
            }
        }
    }

    if is_component {
        diff_component_props(base, current, acc);
    } else {
        diff_element_static_attrs(base, current, acc);
        diff_element_dynamic_attrs(base, current, acc);
    }
}

#[derive(PartialEq, Eq)]
enum ClassSlot {
    Static(String),
    Dynamic(String),
}

fn collect_classes(attrs: &[AttributeModel]) -> Vec<ClassSlot> {
    attrs
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::StaticClass(value) => Some(ClassSlot::Static(value.clone())),
            AttributeModel::DynamicClass(expr) => Some(ClassSlot::Dynamic(expr.source.clone())),
            _ => None,
        })
        .collect()
}

fn condition_sources_unique(conditionals: &[(&str, &DynamicExpr)]) -> bool {
    let mut seen = HashSet::new();
    conditionals
        .iter()
        .all(|(_, condition)| seen.insert(condition.source.as_str()))
}

fn collect_dynamic_classes(attrs: &[AttributeModel]) -> Vec<&DynamicExpr> {
    attrs
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::DynamicClass(expr) => Some(expr),
            _ => None,
        })
        .collect()
}

fn collect_conditionals(attrs: &[AttributeModel]) -> Vec<(&str, &DynamicExpr)> {
    attrs
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::ConditionalClass {
                class_name,
                condition,
            } => Some((class_name.as_str(), condition)),
            _ => None,
        })
        .collect()
}

fn diff_single_class(
    base: &[ClassSlot],
    current: &[ClassSlot],
    base_element: &ElementModel,
    current_element: &ElementModel,
    acc: &mut Accum,
) {
    match (base.first(), current.first()) {
        (None, None) => {}
        (Some(ClassSlot::Static(a)), Some(ClassSlot::Static(b))) => {
            if a != b {
                acc.value(Patch::Class {
                    target: base_element.location,
                    old: Some(a.clone()),
                    new: Some(b.clone()),
                });
            }
        }
        (Some(ClassSlot::Static(a)), None) => {
            acc.value(Patch::Class {
                target: base_element.location,
                old: Some(a.clone()),
                new: None,
            });
        }
        (None, Some(ClassSlot::Static(b))) => {
            acc.value(Patch::Class {
                target: base_element.location,
                old: None,
                new: Some(b.clone()),
            });
        }
        (Some(ClassSlot::Dynamic(a)), Some(ClassSlot::Dynamic(b))) => {
            let _ = (a, b);
            let base_expr = first_dynamic_class(base_element);
            let cur_expr = first_dynamic_class(current_element);
            if let (Some(base_expr), Some(cur_expr)) = (base_expr, cur_expr) {
                diff_dynamic(base_expr, cur_expr, "class expression", acc);
            }
        }
        (Some(ClassSlot::Dynamic(_)), None) | (None, Some(ClassSlot::Dynamic(_))) => {
            acc.rebuild("dynamic class added or removed", current_element.location);
        }
        _ => {
            acc.rebuild(
                "class changed between static and dynamic",
                current_element.location,
            );
        }
    }
}

fn first_dynamic_class(element: &ElementModel) -> Option<&DynamicExpr> {
    element.attributes.iter().find_map(|attr| match attr {
        AttributeModel::DynamicClass(expr) => Some(expr),
        _ => None,
    })
}

fn diff_component_props(base: &ElementModel, current: &ElementModel, acc: &mut Accum) {
    let base_props: Vec<&AttributeModel> = base
        .attributes
        .iter()
        .filter(|attr| {
            !matches!(
                attr,
                AttributeModel::StaticClass(_)
                    | AttributeModel::DynamicClass(_)
                    | AttributeModel::ConditionalClass { .. }
            )
        })
        .collect();
    let cur_props: Vec<&AttributeModel> = current
        .attributes
        .iter()
        .filter(|attr| {
            !matches!(
                attr,
                AttributeModel::StaticClass(_)
                    | AttributeModel::DynamicClass(_)
                    | AttributeModel::ConditionalClass { .. }
            )
        })
        .collect();
    if base_props.len() != cur_props.len() {
        acc.rebuild("component props added or removed", current.location);
        return;
    }
    for (base_prop, cur_prop) in base_props.iter().zip(&cur_props) {
        match (base_prop, cur_prop) {
            (
                AttributeModel::Handler {
                    name: a,
                    handler: ha,
                },
                AttributeModel::Handler {
                    name: b,
                    handler: hb,
                },
            ) => {
                if a != b {
                    acc.rebuild("component event prop changed", current.location);
                    continue;
                }
                match (ha, hb) {
                    (Some(a), Some(b)) => {
                        diff_dynamic(a, b, "component event handler", acc);
                    }
                    (None, None) => {}
                    _ => acc.rebuild("component event handler presence changed", current.location),
                }
            }
            (
                AttributeModel::Dynamic { name: a, value: va },
                AttributeModel::Dynamic { name: b, value: vb },
            ) => {
                if a != b {
                    acc.rebuild(
                        format!("component prop '{a}' changed to '{b}'"),
                        current.location,
                    );
                    continue;
                }
                diff_dynamic(va, vb, "component prop", acc);
            }
            (AttributeModel::AsChild { value: a }, AttributeModel::AsChild { value: b }) => {
                match (a, b) {
                    (Some(a), Some(b)) => {
                        diff_dynamic(a, b, "as_child expression", acc);
                    }
                    (None, None) => {}
                    _ => acc.rebuild("as_child changed", current.location),
                }
            }
            (
                AttributeModel::Static { name: a, value: va },
                AttributeModel::Static { name: b, value: vb },
            ) => {
                if a != b || va != vb {
                    acc.rebuild(format!("component prop '{a}' changed"), current.location);
                }
            }
            _ => acc.rebuild("component prop changed", current.location),
        }
    }
}

fn diff_element_static_attrs(base: &ElementModel, current: &ElementModel, acc: &mut Accum) {
    let base_statics = collect_statics(&base.attributes);
    let cur_statics = collect_statics(&current.attributes);
    if has_duplicates(&base_statics) || has_duplicates(&cur_statics) {
        if base_statics != cur_statics {
            acc.rebuild("duplicate static attributes changed", current.location);
        }
        return;
    }
    let base_dynamic_names = collect_dynamic_names(&base.attributes);
    let cur_dynamic_names = collect_dynamic_names(&current.attributes);
    let mut names: Vec<&str> = Vec::new();
    for (name, _) in &base_statics {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    for (name, _) in &cur_statics {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    for name in names {
        let base_value = base_statics
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value);
        let cur_value = cur_statics
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value);
        match (base_value, cur_value) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                acc.value(Patch::Attribute {
                    target: base.location,
                    name: name.to_string(),
                    old: Some((*a).clone()),
                    new: Some((*b).clone()),
                });
            }
            (Some(a), None) => {
                if cur_dynamic_names.contains(name) {
                    acc.rebuild(
                        format!("attribute '{name}' became dynamic"),
                        current.location,
                    );
                } else {
                    acc.value(Patch::Attribute {
                        target: base.location,
                        name: name.to_string(),
                        old: Some((*a).clone()),
                        new: None,
                    });
                }
            }
            (None, Some(b)) => {
                if base_dynamic_names.contains(name) {
                    acc.rebuild(
                        format!("attribute '{name}' became static"),
                        current.location,
                    );
                } else {
                    acc.value(Patch::Attribute {
                        target: base.location,
                        name: name.to_string(),
                        old: None,
                        new: Some((*b).clone()),
                    });
                }
            }
            (None, None) => {}
        }
    }
}

fn collect_statics(attrs: &[AttributeModel]) -> Vec<(String, StaticAttrValue)> {
    attrs
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::Static { name, value } => Some((name.clone(), value.clone())),
            _ => None,
        })
        .collect()
}

fn has_duplicates(statics: &[(String, StaticAttrValue)]) -> bool {
    let mut seen = HashSet::new();
    for (name, _) in statics {
        if !seen.insert(name.as_str()) {
            return true;
        }
    }
    false
}

fn collect_dynamic_names(attrs: &[AttributeModel]) -> HashSet<String> {
    attrs
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::Dynamic { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn diff_element_dynamic_attrs(base: &ElementModel, current: &ElementModel, acc: &mut Accum) {
    let base_items: Vec<&AttributeModel> = base
        .attributes
        .iter()
        .filter(|attr| {
            matches!(
                attr,
                AttributeModel::Handler { .. }
                    | AttributeModel::Dynamic { .. }
                    | AttributeModel::AsChild { .. }
            )
        })
        .collect();
    let cur_items: Vec<&AttributeModel> = current
        .attributes
        .iter()
        .filter(|attr| {
            matches!(
                attr,
                AttributeModel::Handler { .. }
                    | AttributeModel::Dynamic { .. }
                    | AttributeModel::AsChild { .. }
            )
        })
        .collect();
    if base_items.len() != cur_items.len() {
        acc.rebuild(
            "dynamic attributes or handlers added or removed",
            current.location,
        );
        return;
    }
    for (base_item, cur_item) in base_items.iter().zip(&cur_items) {
        match (base_item, cur_item) {
            (
                AttributeModel::Handler {
                    name: a,
                    handler: ha,
                },
                AttributeModel::Handler {
                    name: b,
                    handler: hb,
                },
            ) => {
                if a != b {
                    acc.rebuild(
                        format!("event handler '{a}' changed to '{b}'"),
                        current.location,
                    );
                    continue;
                }
                match (ha, hb) {
                    (Some(a), Some(b)) => {
                        diff_dynamic(a, b, "event handler", acc);
                    }
                    (None, None) => {}
                    _ => acc.rebuild("event handler presence changed", current.location),
                }
            }
            (
                AttributeModel::Dynamic { name: a, value: va },
                AttributeModel::Dynamic { name: b, value: vb },
            ) => {
                if a != b {
                    acc.rebuild(
                        format!("attribute '{a}' changed to '{b}'"),
                        current.location,
                    );
                    continue;
                }
                diff_dynamic(va, vb, "dynamic attribute", acc);
            }
            (AttributeModel::AsChild { value: a }, AttributeModel::AsChild { value: b }) => {
                match (a, b) {
                    (Some(a), Some(b)) => {
                        diff_dynamic(a, b, "as_child expression", acc);
                    }
                    (None, None) => {}
                    _ => acc.rebuild("as_child changed", current.location),
                }
            }
            _ => acc.rebuild("attribute kind changed", current.location),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WorkId {
    Anchor(usize),
    Base(usize),
    Inserted(usize),
}

#[derive(Clone, PartialEq, Eq)]
enum AnchorKey {
    Element(ElementKind),
    Fragment,
    For,
    Show,
    Expr,
}

fn anchor_key(node: &TemplateNode) -> Option<AnchorKey> {
    match node {
        TemplateNode::Element(element) => {
            if is_static_element(element) {
                None
            } else {
                Some(AnchorKey::Element(element.kind.clone()))
            }
        }
        TemplateNode::Fragment { .. } => Some(AnchorKey::Fragment),
        TemplateNode::For { .. } => Some(AnchorKey::For),
        TemplateNode::Show { .. } => Some(AnchorKey::Show),
        TemplateNode::Expr(_) => Some(AnchorKey::Expr),
        TemplateNode::Text(_) => None,
    }
}

fn is_static_node(node: &TemplateNode) -> bool {
    matches!(node, TemplateNode::Element(element) if is_static_element(element))
}

fn child_list_into(list: &ChildList, base_index: usize) -> ChildList {
    let mut path = list.path.clone();
    path.push(base_index as u32);
    ChildList {
        anchor: list.anchor.clone(),
        path,
    }
}

fn diff_children_list(
    base_nodes: &[TemplateNode],
    cur_nodes: &[TemplateNode],
    base_list: &ChildList,
    cur_fallback: SourcePosition,
    acc: &mut Accum,
) {
    let base_anchors: Vec<(usize, AnchorKey)> = base_nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| anchor_key(node).map(|key| (index, key)))
        .collect();
    let cur_anchors: Vec<(usize, AnchorKey)> = cur_nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| anchor_key(node).map(|key| (index, key)))
        .collect();
    if base_anchors.len() != cur_anchors.len()
        || base_anchors
            .iter()
            .zip(&cur_anchors)
            .any(|((_, a), (_, b))| a != b)
    {
        let location = cur_anchors
            .iter()
            .enumerate()
            .find(|(slot, (_, key))| {
                base_anchors.get(*slot).map(|(_, base_key)| base_key) != Some(key)
            })
            .map(|(_, (index, _))| node_location(&cur_nodes[*index], cur_fallback))
            .unwrap_or(cur_fallback);
        acc.rebuild(
            "dynamic elements, components, fragments, For/Show, or expressions added, removed, or reordered",
            location,
        );
        return;
    }

    let mut base_anchor_pair = vec![None; base_nodes.len()];
    let mut cur_anchor_pair = vec![None; cur_nodes.len()];
    for (pair, ((base_index, _), (cur_index, _))) in
        base_anchors.iter().zip(&cur_anchors).enumerate()
    {
        base_anchor_pair[*base_index] = Some(pair);
        cur_anchor_pair[*cur_index] = Some(pair);
    }

    let mut base_static_match: Vec<Option<usize>> = vec![None; base_nodes.len()];
    let mut cur_static_match: Vec<Option<usize>> = vec![None; cur_nodes.len()];
    let mut base_text_match: Vec<Option<usize>> = vec![None; base_nodes.len()];
    let mut cur_text_match: Vec<Option<usize>> = vec![None; cur_nodes.len()];

    let base_static: Vec<usize> = (0..base_nodes.len())
        .filter(|index| is_static_node(&base_nodes[*index]))
        .collect();
    let cur_static: Vec<usize> = (0..cur_nodes.len())
        .filter(|index| is_static_node(&cur_nodes[*index]))
        .collect();
    let cur_specs: Vec<StaticElementSpec> = cur_static
        .iter()
        .map(|index| match &cur_nodes[*index] {
            TemplateNode::Element(element) => static_element_spec(element),
            _ => unreachable!("static node is an element"),
        })
        .collect();
    let mut cur_used = vec![false; cur_static.len()];
    for base_index in &base_static {
        let base_spec = match &base_nodes[*base_index] {
            TemplateNode::Element(element) => static_element_spec(element),
            _ => unreachable!("static node is an element"),
        };
        if let Some(pos) = cur_static
            .iter()
            .enumerate()
            .position(|(pos, _)| !cur_used[pos] && cur_specs[pos] == base_spec)
        {
            cur_used[pos] = true;
            let cur_index = cur_static[pos];
            base_static_match[*base_index] = Some(cur_index);
            cur_static_match[cur_index] = Some(*base_index);
        }
    }
    for base_index in &base_static {
        if base_static_match[*base_index].is_some() {
            continue;
        }
        let base_tag = match &base_nodes[*base_index] {
            TemplateNode::Element(ElementModel {
                kind: ElementKind::Intrinsic { name },
                ..
            }) => name.clone(),
            _ => continue,
        };
        if let Some(pos) = cur_static.iter().enumerate().position(|(pos, cur_index)| {
            !cur_used[pos]
                && matches!(
                    &cur_nodes[*cur_index],
                    TemplateNode::Element(ElementModel {
                        kind: ElementKind::Intrinsic { name },
                        ..
                    }) if *name == base_tag
                )
        }) {
            cur_used[pos] = true;
            let cur_index = cur_static[pos];
            base_static_match[*base_index] = Some(cur_index);
            cur_static_match[cur_index] = Some(*base_index);
        }
    }

    let base_texts: Vec<usize> = (0..base_nodes.len())
        .filter(|index| matches!(base_nodes[*index], TemplateNode::Text(_)))
        .collect();
    let cur_texts: Vec<usize> = (0..cur_nodes.len())
        .filter(|index| matches!(cur_nodes[*index], TemplateNode::Text(_)))
        .collect();
    for (base_index, cur_index) in base_texts.iter().zip(&cur_texts) {
        base_text_match[*base_index] = Some(*cur_index);
        cur_text_match[*cur_index] = Some(*base_index);
    }

    for (base_index, cur_index) in base_static_match.iter().enumerate() {
        let Some(cur_index) = cur_index else {
            continue;
        };
        let (TemplateNode::Element(base_element), TemplateNode::Element(cur_element)) =
            (&base_nodes[base_index], &cur_nodes[*cur_index])
        else {
            continue;
        };
        if is_static_element(base_element) && is_static_element(cur_element) {
            let same = static_element_spec(base_element) == static_element_spec(cur_element);
            if !same {
                diff_element(base_element, cur_element, acc);
            }
        }
    }

    for (base_index, cur_index) in base_text_match.iter().enumerate() {
        let Some(cur_index) = cur_index else {
            continue;
        };
        let (TemplateNode::Text(base_text), TemplateNode::Text(cur_text)) =
            (&base_nodes[base_index], &cur_nodes[*cur_index])
        else {
            continue;
        };
        if base_text != cur_text {
            acc.value(Patch::Text {
                target: ChildAddress {
                    parent: base_list.clone(),
                    child_index: base_index as u32,
                },
                old: Some(base_text.clone()),
                new: Some(cur_text.clone()),
            });
        }
    }

    // Diff matched anchors recursively.
    for ((base_index, _), (cur_index, _)) in base_anchors.iter().zip(&cur_anchors) {
        let base_node = &base_nodes[*base_index];
        let cur_node = &cur_nodes[*cur_index];
        match (base_node, cur_node) {
            (TemplateNode::Element(base_element), TemplateNode::Element(cur_element)) => {
                diff_element(base_element, cur_element, acc)
            }
            (TemplateNode::Fragment { children: a }, TemplateNode::Fragment { children: b }) => {
                let list = child_list_into(base_list, *base_index);
                diff_children_list(a, b, &list, cur_fallback, acc);
            }
            (
                TemplateNode::For {
                    header: base_header,
                    children: base_children,
                },
                TemplateNode::For {
                    header: cur_header,
                    children: cur_children,
                },
            ) => {
                if diff_for_header(base_header, cur_header, acc) {
                    let list = child_list_into(base_list, *base_index);
                    diff_children_list(base_children, cur_children, &list, cur_fallback, acc);
                }
            }
            (
                TemplateNode::Show {
                    header: base_header,
                    children: base_children,
                },
                TemplateNode::Show {
                    header: cur_header,
                    children: cur_children,
                },
            ) => {
                if diff_show_header(base_header, cur_header, acc) {
                    let list = child_list_into(base_list, *base_index);
                    diff_children_list(base_children, cur_children, &list, cur_fallback, acc);
                }
            }
            (TemplateNode::Expr(base_expr), TemplateNode::Expr(cur_expr)) => {
                diff_dynamic(base_expr, cur_expr, "expression", acc);
            }
            _ => {}
        }
    }

    // Build the structural edit script for this children list.
    let mut working: Vec<WorkId> = Vec::with_capacity(base_nodes.len());
    let mut base_kept = vec![false; base_nodes.len()];
    for index in 0..base_nodes.len() {
        if let Some(pair) = base_anchor_pair[index] {
            working.push(WorkId::Anchor(pair));
            base_kept[index] = true;
        } else if base_static_match[index].is_some() || base_text_match[index].is_some() {
            working.push(WorkId::Base(index));
            base_kept[index] = true;
        } else {
            working.push(WorkId::Base(index));
        }
    }
    let mut target: Vec<WorkId> = Vec::with_capacity(cur_nodes.len());
    for index in 0..cur_nodes.len() {
        if let Some(pair) = cur_anchor_pair[index] {
            target.push(WorkId::Anchor(pair));
        } else if let Some(base_index) = cur_static_match[index].or(cur_text_match[index]) {
            target.push(WorkId::Base(base_index));
        } else {
            target.push(WorkId::Inserted(index));
        }
    }

    let mut script: Vec<Patch> = Vec::new();
    let script_result = build_structural_script(
        base_nodes,
        cur_nodes,
        base_list,
        &mut working,
        &base_kept,
        &target,
        &mut script,
    );
    match script_result {
        Ok(()) => {
            for patch in script {
                acc.structural(patch);
            }
        }
        Err(message) => {
            acc.rebuild(
                format!("static children could not be aligned: {message}"),
                cur_fallback,
            );
        }
    }
}

fn build_structural_script(
    base_nodes: &[TemplateNode],
    cur_nodes: &[TemplateNode],
    base_list: &ChildList,
    working: &mut Vec<WorkId>,
    base_kept: &[bool],
    target: &[WorkId],
    script: &mut Vec<Patch>,
) -> Result<(), String> {
    for index in (0..base_nodes.len()).rev() {
        if base_kept[index] {
            continue;
        }
        match &base_nodes[index] {
            TemplateNode::Element(element) => {
                if !is_static_element(element) {
                    return Err("non-static element removed".to_string());
                }
                script.push(Patch::RemoveSubtree {
                    target: ChildAddress {
                        parent: base_list.clone(),
                        child_index: index as u32,
                    },
                    baseline: element.location,
                });
            }
            TemplateNode::Text(text) => {
                script.push(Patch::Text {
                    target: ChildAddress {
                        parent: base_list.clone(),
                        child_index: index as u32,
                    },
                    old: Some(text.clone()),
                    new: None,
                });
            }
            _ => return Err("dynamic anchor removed".to_string()),
        }
        if index >= working.len() {
            return Err("working list index out of bounds".to_string());
        }
        working.remove(index);
    }

    let target_existing: Vec<WorkId> = target
        .iter()
        .copied()
        .filter(|id| !matches!(id, WorkId::Inserted(_)))
        .collect();
    if target_existing.len() != working.len() {
        return Err("kept children count mismatch".to_string());
    }

    let mut pos = 0usize;
    while pos < target_existing.len() {
        if working[pos] == target_existing[pos] {
            pos += 1;
            continue;
        }
        let desired = target_existing[pos];
        if is_movable_id(desired, base_nodes) {
            let k = working
                .iter()
                .position(|id| *id == desired)
                .ok_or_else(|| "desired child missing".to_string())?;
            if k <= pos {
                return Err("unexpected move source".to_string());
            }
            let baseline = movable_baseline(desired, base_nodes)?;
            script.push(Patch::MoveSubtree {
                parent: base_list.clone(),
                baseline,
                from_index: k as u32,
                to_index: pos as u32,
            });
            let id = working.remove(k);
            working.insert(pos, id);
        } else {
            let mut guard = 0usize;
            while working[pos] != desired {
                let blocking = working[pos];
                if !is_movable_id(blocking, base_nodes) {
                    return Err("unsupported child reorder".to_string());
                }
                let k = working
                    .iter()
                    .position(|id| *id == desired)
                    .ok_or_else(|| "desired child missing".to_string())?;
                if k <= pos {
                    return Err("unexpected reorder source".to_string());
                }
                let baseline = movable_baseline(blocking, base_nodes)?;
                script.push(Patch::MoveSubtree {
                    parent: base_list.clone(),
                    baseline,
                    from_index: pos as u32,
                    to_index: k as u32,
                });
                let id = working.remove(pos);
                working.insert(k, id);
                guard += 1;
                if guard > working.len() + 1 {
                    return Err("reorder did not converge".to_string());
                }
            }
        }
    }
    if working.as_slice() != target_existing.as_slice() {
        return Err("reorder failed".to_string());
    }

    for index in 0..target.len() {
        match target[index] {
            WorkId::Inserted(cur_index) => {
                match &cur_nodes[cur_index] {
                    TemplateNode::Element(element) if is_static_element(element) => {
                        script.push(Patch::InsertSubtree {
                            parent: base_list.clone(),
                            index: index as u32,
                            subtree: static_element_spec(element),
                        });
                    }
                    TemplateNode::Text(text) => {
                        script.push(Patch::Text {
                            target: ChildAddress {
                                parent: base_list.clone(),
                                child_index: index as u32,
                            },
                            old: None,
                            new: Some(text.clone()),
                        });
                    }
                    _ => return Err("non-static child inserted".to_string()),
                }
                working.insert(index, WorkId::Inserted(cur_index));
            }
            other => {
                if index >= working.len() || working[index] != other {
                    return Err("target alignment failed".to_string());
                }
            }
        }
    }
    if working.as_slice() != target {
        return Err("final alignment failed".to_string());
    }
    Ok(())
}

fn movable_baseline(id: WorkId, base_nodes: &[TemplateNode]) -> Result<SourcePosition, String> {
    match id {
        WorkId::Base(index) => match &base_nodes[index] {
            TemplateNode::Element(element) if is_static_element(element) => Ok(element.location),
            _ => Err("moved child is not a static element".to_string()),
        },
        _ => Err("moved child is not a base element".to_string()),
    }
}

fn is_movable_id(id: WorkId, base_nodes: &[TemplateNode]) -> bool {
    match id {
        WorkId::Base(index) => match &base_nodes[index] {
            TemplateNode::Element(element) => is_static_element(element),
            _ => false,
        },
        _ => false,
    }
}

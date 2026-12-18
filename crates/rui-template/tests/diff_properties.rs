#![cfg(feature = "source-scan")]

//! Deterministic property test: applying patches to the baseline model yields the edited model.

use std::collections::BTreeMap;

use rui_template::{
    AttributeModel, ChildList, ClassMacroKind, DiffOutcome, ElementKind, FileScan, ParentAnchor,
    Patch, SourcePosition, StaticAttrValue, StaticChildSpec, StaticElementSpec, TemplateNode,
    diff_source, scan_file,
};

const SEED: u64 = 0x0005_EED2_026A_11CE;
const CASES: usize = 60;
const ROUNDS: usize = 4;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn chance(&mut self, denominator: u64) -> bool {
        self.next().is_multiple_of(denominator)
    }
}

#[derive(Clone, Debug)]
enum GAttr {
    Str(String),
    Num(i64),
    Bool(bool),
}

#[derive(Clone, Debug)]
struct GElement {
    tag: &'static str,
    class: Option<String>,
    conditionals: Vec<(String, String)>,
    attrs: BTreeMap<&'static str, GAttr>,
    children: Vec<GNode>,
}

#[derive(Clone, Debug)]
enum GNode {
    Element(GElement),
    Text(String),
}

#[derive(Clone, Debug)]
struct GDoc {
    tw: [String; 2],
    variants_base: String,
    variants_sm: String,
    variants_md: String,
    root: GElement,
}

const CLASS_POOL: &[&str] = &[
    "flex",
    "grid",
    "p-2",
    "p-4",
    "gap-1",
    "gap-2",
    "text-sm",
    "text-lg",
    "rounded-md",
    "font-medium",
    "items-center",
    "bg-card",
];

const TEXT_POOL: &[&str] = &[
    "Alpha",
    "Beta",
    "AπBπC",
    "Hello World",
    "Zeta",
    "One",
    "Two",
];

const CONDITIONAL_POOL: &[&str] = &["active", "selected", "hot", "cold", "open", "busy"];

const ELEMENT_TAGS: &[&str] = &["span", "p", "b", "li"];

const ATTR_KEYS: &[&str] = &["label", "test-id", "data-count", "disabled"];

fn join_classes(rng: &mut Rng) -> String {
    let count = 1 + rng.below(3);
    let mut parts = Vec::new();
    for _ in 0..count {
        parts.push(CLASS_POOL[rng.below(CLASS_POOL.len())]);
    }
    parts.join(" ")
}

fn allowed_attr(key: &str, rng: &mut Rng) -> GAttr {
    match key {
        "label" => GAttr::Str(format!("Label {}", rng.below(5))),
        "test-id" => GAttr::Str(format!("id-{}", rng.below(5))),
        "data-count" => GAttr::Num(rng.below(20) as i64),
        "disabled" => GAttr::Bool(rng.below(2) == 0),
        other => panic!("unexpected attr key {other}"),
    }
}

fn set_attr(element: &mut GElement, key: &'static str, rng: &mut Rng) {
    let current = element.attrs.get(key);
    for _ in 0..8 {
        let candidate = allowed_attr(key, rng);
        let same = match (&current, &candidate) {
            (Some(GAttr::Str(a)), GAttr::Str(b)) => a == b,
            (Some(GAttr::Num(a)), GAttr::Num(b)) => a == b,
            (Some(GAttr::Bool(a)), GAttr::Bool(b)) => a == b,
            _ => false,
        };
        if !same {
            element.attrs.insert(key, candidate);
            return;
        }
    }
    element.attrs.insert(key, allowed_attr(key, rng));
}

fn mutate_attr(element: &mut GElement, rng: &mut Rng) {
    let key = ATTR_KEYS[rng.below(ATTR_KEYS.len())];
    if element.attrs.contains_key(key) && rng.chance(4) {
        element.attrs.remove(key);
    } else {
        set_attr(element, key, rng);
    }
}

fn random_class(rng: &mut Rng) -> Option<String> {
    match rng.below(4) {
        0 => None,
        _ => Some(join_classes(rng)),
    }
}

fn random_text(rng: &mut Rng) -> String {
    format!(
        "{}-{}",
        TEXT_POOL[rng.below(TEXT_POOL.len())],
        rng.below(10)
    )
}

fn make_element(rng: &mut Rng, depth: usize) -> GElement {
    let tag = ELEMENT_TAGS[rng.below(ELEMENT_TAGS.len())];
    let mut element = GElement {
        tag,
        class: random_class(rng),
        conditionals: Vec::new(),
        attrs: BTreeMap::new(),
        children: Vec::new(),
    };
    let attr_count = rng.below(3);
    for _ in 0..attr_count {
        let key = ATTR_KEYS[rng.below(ATTR_KEYS.len())];
        set_attr(&mut element, key, rng);
    }
    match rng.below(4) {
        0 => {}
        1 => element.children.push(GNode::Text(random_text(rng))),
        2 => {
            element.children.push(GNode::Text(random_text(rng)));
            element.children.push(GNode::Text(random_text(rng)));
        }
        _ if depth > 0 => {
            element
                .children
                .push(GNode::Element(make_element(rng, depth - 1)));
        }
        _ => element.children.push(GNode::Text(random_text(rng))),
    }
    element
}

fn make_node(rng: &mut Rng) -> GNode {
    if rng.chance(3) {
        GNode::Text(random_text(rng))
    } else {
        GNode::Element(make_element(rng, 1))
    }
}

fn make_doc(rng: &mut Rng) -> GDoc {
    let mut root = GElement {
        tag: "div",
        class: random_class(rng),
        conditionals: vec![
            (
                "flag".to_string(),
                CONDITIONAL_POOL[rng.below(CONDITIONAL_POOL.len())].to_string(),
            ),
            (
                "open".to_string(),
                CONDITIONAL_POOL[rng.below(CONDITIONAL_POOL.len())].to_string(),
            ),
        ],
        attrs: BTreeMap::new(),
        children: Vec::new(),
    };
    for _ in 0..rng.below(3) {
        let key = ATTR_KEYS[rng.below(ATTR_KEYS.len())];
        set_attr(&mut root, key, rng);
    }
    let child_count = 2 + rng.below(4);
    for _ in 0..child_count {
        root.children.push(make_node(rng));
    }
    GDoc {
        tw: [join_classes(rng), join_classes(rng)],
        variants_base: join_classes(rng),
        variants_sm: join_classes(rng),
        variants_md: join_classes(rng),
        root,
    }
}

fn render_attr(out: &mut String, name: &str, attr: &GAttr) {
    match attr {
        GAttr::Str(value) => out.push_str(&format!(" {name}=\"{value}\"")),
        GAttr::Num(value) => out.push_str(&format!(" {name}={value}")),
        GAttr::Bool(true) => out.push_str(&format!(" {name}")),
        GAttr::Bool(false) => out.push_str(&format!(" {name}={{false}}")),
    }
}

fn render_element(element: &GElement, indent: usize, out: &mut String) {
    let spaces = " ".repeat(indent);
    out.push_str(&spaces);
    out.push('<');
    out.push_str(element.tag);
    if let Some(class) = &element.class {
        out.push_str(&format!(" class=\"{class}\""));
    }
    for (condition, name) in &element.conditionals {
        out.push_str(&format!(" class:{name}={condition}"));
    }
    for (name, attr) in &element.attrs {
        render_attr(out, name, attr);
    }
    if element.children.is_empty() {
        out.push_str(" />");
        return;
    }
    out.push('>');
    for child in &element.children {
        out.push('\n');
        match child {
            GNode::Text(text) => {
                out.push_str(&" ".repeat(indent + 4));
                out.push('"');
                out.push_str(text);
                out.push('"');
            }
            GNode::Element(child) => render_element(child, indent + 4, out),
        }
    }
    out.push('\n');
    out.push_str(&spaces);
    out.push_str("</");
    out.push_str(element.tag);
    out.push('>');
}

fn render_doc(doc: &GDoc) -> String {
    let mut out = String::new();
    out.push_str("use rui::prelude::*;\n\n");
    out.push_str(&format!(
        "const TW: Class = tw!(\"{}\", \"{}\");\n",
        doc.tw[0], doc.tw[1]
    ));
    out.push_str(&format!(
        "const V: Class = variants! {{ Style {{ base: \"{}\", size: {{ sm: \"{}\", md: \"{}\" }} }} }};\n\n",
        doc.variants_base, doc.variants_sm, doc.variants_md
    ));
    out.push_str("fn app() -> impl View {\n    view! {\n");
    render_element(&doc.root, 8, &mut out);
    out.push_str("\n    }\n}\n");
    out
}

fn mutate_text(rng: &mut Rng, current: &str) -> String {
    for _ in 0..8 {
        let candidate = random_text(rng);
        if candidate != current {
            return candidate;
        }
    }
    format!("{current}-changed")
}

fn mutate_class_literal(rng: &mut Rng, current: &str) -> String {
    for _ in 0..8 {
        let candidate = join_classes(rng);
        if candidate != current {
            return candidate;
        }
    }
    format!("{current} p-2")
}

fn mutate_doc(doc: &mut GDoc, rng: &mut Rng) -> usize {
    let operation = rng.below(10);
    match operation {
        0 => {
            let index = rng.below(2);
            doc.tw[index] = mutate_class_literal(rng, &doc.tw[index]);
        }
        1 => match rng.below(3) {
            0 => doc.variants_base = mutate_class_literal(rng, &doc.variants_base),
            1 => doc.variants_sm = mutate_class_literal(rng, &doc.variants_sm),
            _ => doc.variants_md = mutate_class_literal(rng, &doc.variants_md),
        },
        2 => {
            doc.root.class = match &doc.root.class {
                Some(old) if rng.chance(2) => Some(mutate_class_literal(rng, old)),
                Some(_) if rng.chance(2) => None,
                _ => Some(join_classes(rng)),
            };
        }
        3 => {
            let index = rng.below(doc.root.conditionals.len());
            let old = doc.root.conditionals[index].1.clone();
            let mut next = CONDITIONAL_POOL[rng.below(CONDITIONAL_POOL.len())].to_string();
            if next == old {
                next.push_str("-alt");
            }
            doc.root.conditionals[index].1 = next;
        }
        4 => mutate_attr(&mut doc.root, rng),
        5 => {
            if !doc.root.children.is_empty() {
                let index = rng.below(doc.root.children.len());
                match &mut doc.root.children[index] {
                    GNode::Text(text) => *text = mutate_text(rng, text),
                    GNode::Element(element) => match rng.below(4) {
                        0 => {
                            element.class = match &element.class {
                                Some(old) if rng.chance(2) => Some(mutate_class_literal(rng, old)),
                                Some(_) if rng.chance(2) => None,
                                _ => Some(join_classes(rng)),
                            };
                        }
                        1 => mutate_attr(element, rng),
                        _ => {
                            if let Some(GNode::Text(text)) = element
                                .children
                                .iter_mut()
                                .find(|child| matches!(child, GNode::Text(_)))
                            {
                                *text = mutate_text(rng, text);
                            } else {
                                element.children.push(GNode::Text(random_text(rng)));
                            }
                        }
                    },
                }
            } else {
                doc.root.children.push(make_node(rng));
            }
        }
        6 => {
            let index = rng.below(doc.root.children.len() + 1);
            doc.root
                .children
                .insert(index, GNode::Element(make_element(rng, 1)));
        }
        7 => {
            let index = rng.below(doc.root.children.len() + 1);
            doc.root
                .children
                .insert(index, GNode::Text(random_text(rng)));
        }
        8 => {
            if !doc.root.children.is_empty() {
                let index = rng.below(doc.root.children.len());
                doc.root.children.remove(index);
            }
        }
        _ => {
            if doc.root.children.len() >= 2 {
                let a = rng.below(doc.root.children.len());
                let mut b = rng.below(doc.root.children.len());
                if a == b {
                    b = (b + 1) % doc.root.children.len();
                }
                doc.root.children.swap(a, b);
            }
        }
    }
    operation
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SemNode {
    Element(SemElement),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemElement {
    tag: String,
    class: Option<String>,
    conditional: BTreeMap<String, String>,
    attrs: BTreeMap<String, StaticAttrValue>,
    children: Vec<SemNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemFile {
    root: SemElement,
    tw: BTreeMap<String, String>,
    variants: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct LiveMacro {
    kind: ClassMacroKind,
    invocation: SourcePosition,
    entries: Vec<(u32, String, String)>,
}

#[derive(Debug, Clone)]
struct LiveElement {
    location: Option<SourcePosition>,
    tag: String,
    class: Option<String>,
    conditional: BTreeMap<String, String>,
    attrs: BTreeMap<String, StaticAttrValue>,
    children: Vec<LiveNode>,
}

#[derive(Debug, Clone)]
enum LiveNode {
    Element(LiveElement),
    Text(String),
}

#[derive(Debug, Clone)]
struct LiveFile {
    root: LiveElement,
    macros: Vec<LiveMacro>,
}

fn live_from_element(element: &rui_template::ElementModel) -> LiveElement {
    let tag = match &element.kind {
        ElementKind::Intrinsic { name } => name.clone(),
        other => panic!("generator only produces intrinsic elements, got {other:?}"),
    };
    let mut class = None;
    let mut conditional = BTreeMap::new();
    let mut attrs = BTreeMap::new();
    for attr in &element.attributes {
        match attr {
            AttributeModel::StaticClass(value) => class = Some(value.clone()),
            AttributeModel::ConditionalClass {
                class_name,
                condition,
            } => {
                conditional.insert(condition.source.clone(), class_name.clone());
            }
            AttributeModel::Static { name, value } => {
                attrs.insert(name.clone(), value.clone());
            }
            other => panic!("unexpected generated attribute: {other:?}"),
        }
    }
    let children = element
        .children
        .iter()
        .map(|node| match node {
            TemplateNode::Element(child) => LiveNode::Element(live_from_element(child)),
            TemplateNode::Text(text) => LiveNode::Text(text.clone()),
            other => panic!("unexpected generated child: {other:?}"),
        })
        .collect();
    LiveElement {
        location: Some(element.location),
        tag,
        class,
        conditional,
        attrs,
        children,
    }
}

fn live_from_spec(spec: &StaticElementSpec) -> LiveElement {
    let mut attrs = BTreeMap::new();
    for attr in &spec.attributes {
        attrs.insert(attr.name.clone(), attr.value.clone());
    }
    let children = spec
        .children
        .iter()
        .map(|child| match child {
            StaticChildSpec::Text(text) => LiveNode::Text(text.clone()),
            StaticChildSpec::Element(element) => LiveNode::Element(live_from_spec(element)),
        })
        .collect();
    LiveElement {
        location: None,
        tag: spec.tag.clone(),
        class: spec.class.clone(),
        conditional: BTreeMap::new(),
        attrs,
        children,
    }
}

fn live_from_scan(scan: &FileScan) -> LiveFile {
    let mut macros = Vec::new();
    let mut root = None;
    for site in &scan.macros {
        if let Some(view) = &site.view
            && root.is_none()
        {
            match &view.root {
                TemplateNode::Element(element) => root = Some(live_from_element(element)),
                other => panic!("unexpected generated root: {other:?}"),
            }
        }
        if let Some(class) = &site.class {
            macros.push(LiveMacro {
                kind: class.kind,
                invocation: class.invocation,
                entries: class
                    .literals
                    .iter()
                    .map(|literal| (literal.index, literal.key.clone(), literal.value.clone()))
                    .collect(),
            });
        }
    }
    LiveFile {
        root: root.expect("generated view root"),
        macros,
    }
}

fn sem_from_live_element(element: &LiveElement) -> SemElement {
    let children = element
        .children
        .iter()
        .map(|child| match child {
            LiveNode::Element(child) => SemNode::Element(sem_from_live_element(child)),
            LiveNode::Text(text) => SemNode::Text(text.clone()),
        })
        .collect();
    SemElement {
        tag: element.tag.clone(),
        class: element.class.clone(),
        conditional: element.conditional.clone(),
        attrs: element.attrs.clone(),
        children,
    }
}

fn sem_from_live(file: &LiveFile) -> SemFile {
    let mut tw = BTreeMap::new();
    let mut variants = BTreeMap::new();
    for live in &file.macros {
        for (_, key, value) in &live.entries {
            match live.kind {
                ClassMacroKind::Tw => tw.insert(key.clone(), value.clone()),
                ClassMacroKind::Variants => variants.insert(key.clone(), value.clone()),
            };
        }
    }
    SemFile {
        root: sem_from_live_element(&file.root),
        tw,
        variants,
    }
}

fn scan_semantic(source: &str) -> SemFile {
    let scan = scan_file("generated.rs", source).expect("generated source scans");
    sem_from_live(&live_from_scan(&scan))
}

fn find_element_mut(element: &mut LiveElement, target: SourcePosition) -> Option<&mut LiveElement> {
    if element.location == Some(target) {
        return Some(element);
    }
    for child in &mut element.children {
        if let LiveNode::Element(child) = child
            && let Some(found) = find_element_mut(child, target)
        {
            return Some(found);
        }
    }
    None
}

fn child_list_element_mut<'a>(
    root: &'a mut LiveElement,
    parent: &ChildList,
) -> &'a mut LiveElement {
    assert!(
        parent.path.is_empty(),
        "property generator has no transparent containers"
    );
    match parent.anchor {
        ParentAnchor::Element { baseline } => {
            find_element_mut(root, baseline).expect("patch parent element exists in baseline")
        }
        ParentAnchor::Template { baseline } => {
            assert_eq!(baseline, root.location.expect("baseline root location"));
            root
        }
    }
}

fn apply_patches(scan: &FileScan, patches: &[Patch]) -> LiveFile {
    let mut live = live_from_scan(scan);
    for patch in patches {
        match patch {
            Patch::Class { target, old, new } => {
                let element = find_element_mut(&mut live.root, *target).expect("class target");
                assert_eq!(&element.class, old, "class old value mismatch");
                element.class = new.clone();
            }
            Patch::ConditionalClass {
                target,
                condition,
                old,
                new,
            } => {
                let element =
                    find_element_mut(&mut live.root, *target).expect("conditional target");
                let current = element
                    .conditional
                    .get_mut(condition)
                    .expect("condition exists");
                assert_eq!(current, old, "conditional class old value mismatch");
                *current = new.clone();
            }
            Patch::Attribute {
                target,
                name,
                old,
                new,
            } => {
                let element = find_element_mut(&mut live.root, *target).expect("attr target");
                let current = element.attrs.get(name);
                assert_eq!(
                    current,
                    old.as_ref(),
                    "attribute old value mismatch for {name}"
                );
                match new {
                    Some(value) => {
                        element.attrs.insert(name.clone(), value.clone());
                    }
                    None => {
                        element.attrs.remove(name);
                    }
                }
            }
            Patch::Text { target, old, new } => {
                let parent = child_list_element_mut(&mut live.root, &target.parent);
                let index = target.child_index as usize;
                match (old, new) {
                    (Some(old_value), Some(new_value)) => {
                        let LiveNode::Text(text) = &mut parent.children[index] else {
                            panic!("text value patch targets a non-text child");
                        };
                        assert_eq!(text, old_value, "text old value mismatch");
                        *text = new_value.clone();
                    }
                    (Some(old_value), None) => {
                        assert!(index < parent.children.len(), "text removal index");
                        let removed = parent.children.remove(index);
                        match removed {
                            LiveNode::Text(text) => assert_eq!(&text, old_value),
                            other => panic!("text removal targets {other:?}"),
                        }
                    }
                    (None, Some(new_value)) => {
                        assert!(index <= parent.children.len(), "text insertion index");
                        parent
                            .children
                            .insert(index, LiveNode::Text(new_value.clone()));
                    }
                    (None, None) => panic!("empty text patch"),
                }
            }
            Patch::RemoveSubtree { target, baseline } => {
                let parent = child_list_element_mut(&mut live.root, &target.parent);
                let index = target.child_index as usize;
                assert!(index < parent.children.len(), "remove subtree index");
                let removed = parent.children.remove(index);
                match removed {
                    LiveNode::Element(element) => {
                        assert_eq!(element.location, Some(*baseline));
                    }
                    other => panic!("remove subtree targets {other:?}"),
                }
            }
            Patch::InsertSubtree {
                parent: list,
                index,
                subtree,
            } => {
                let parent = child_list_element_mut(&mut live.root, list);
                let index = *index as usize;
                assert!(index <= parent.children.len(), "insert subtree index");
                parent
                    .children
                    .insert(index, LiveNode::Element(live_from_spec(subtree)));
            }
            Patch::MoveSubtree {
                parent: list,
                baseline,
                from_index,
                to_index,
            } => {
                let parent = child_list_element_mut(&mut live.root, list);
                let from = *from_index as usize;
                let to = *to_index as usize;
                assert!(from < parent.children.len(), "move from index");
                let moved = parent.children.remove(from);
                match &moved {
                    LiveNode::Element(element) => assert_eq!(element.location, Some(*baseline)),
                    other => panic!("move subtree targets {other:?}"),
                }
                assert!(to <= parent.children.len(), "move to index");
                parent.children.insert(to, moved);
            }
            Patch::ClassText {
                kind,
                invocation,
                literal_index,
                key,
                old,
                new,
            } => {
                let macro_site = live
                    .macros
                    .iter_mut()
                    .find(|site| site.kind == *kind && site.invocation == *invocation)
                    .expect("class macro exists in baseline");
                let entry = macro_site
                    .entries
                    .iter_mut()
                    .find(|(index, entry_key, _)| index == literal_index && entry_key == key)
                    .expect("class literal exists in baseline");
                assert_eq!(&entry.2, old, "class text old value mismatch");
                entry.2 = new.clone();
            }
        }
    }
    live
}

fn check_case(seed: u64, baseline: &str, current: &str) {
    let outcome = diff_source(baseline, current);
    match outcome {
        DiffOutcome::Unchanged => {
            assert_eq!(
                scan_semantic(baseline),
                scan_semantic(current),
                "unchanged outcome but semantic difference (seed {seed})"
            );
        }
        DiffOutcome::Patches(patches) => {
            let baseline_scan = scan_file("generated.rs", baseline).expect("baseline scan");
            let applied = sem_from_live(&apply_patches(&baseline_scan, &patches));
            let expected = scan_semantic(current);
            assert_eq!(
                applied, expected,
                "patches did not yield the edited model (seed {seed})\nbaseline:\n{baseline}\ncurrent:\n{current}\npatches: {patches:#?}"
            );
        }
        DiffOutcome::RebuildRequired { reason, patches } => {
            panic!(
                "generator produced a rebuild (seed {seed}): {reason:?} with {patches:#?}\nbaseline:\n{baseline}\ncurrent:\n{current}"
            );
        }
        DiffOutcome::SyntaxError(error) => {
            panic!(
                "generator produced invalid source (seed {seed}): {error:?}\ncurrent:\n{current}"
            );
        }
    }
}

#[test]
fn patches_applied_to_the_old_model_reproduce_the_new_model() {
    let mut rng = Rng(SEED);
    let mut patched_rounds = 0usize;
    let mut unchanged_rounds = 0usize;
    let mut seen_kinds = [false; 8];
    for case in 0..CASES {
        let mut doc = make_doc(&mut rng);
        let baseline = render_doc(&doc);
        let baseline_scan = scan_file("generated.rs", &baseline);
        assert!(baseline_scan.is_ok(), "baseline must scan for case {case}");
        for round in 0..ROUNDS {
            mutate_doc(&mut doc, &mut rng);
            let mut current = render_doc(&doc);
            let seed = SEED ^ ((case as u64) << 32) ^ round as u64;
            if rng.chance(2) {
                let mut prefix = String::new();
                for line in 0..rng.below(4) {
                    prefix.push_str(&format!("// shifted line {line}\n"));
                }
                current = format!("{prefix}{current}");
            }
            if rng.chance(2) {
                current = current.replace('\n', "\r\n");
            }
            let outcome = diff_source(&baseline, &current);
            match &outcome {
                DiffOutcome::Patches(patches) => {
                    patched_rounds += 1;
                    for patch in patches {
                        match patch {
                            Patch::Class { .. } => seen_kinds[0] = true,
                            Patch::ConditionalClass { .. } => seen_kinds[1] = true,
                            Patch::Text { .. } => seen_kinds[2] = true,
                            Patch::Attribute { .. } => seen_kinds[3] = true,
                            Patch::InsertSubtree { .. } => seen_kinds[4] = true,
                            Patch::RemoveSubtree { .. } => seen_kinds[5] = true,
                            Patch::MoveSubtree { .. } => seen_kinds[6] = true,
                            Patch::ClassText { .. } => seen_kinds[7] = true,
                        }
                    }
                }
                DiffOutcome::Unchanged => unchanged_rounds += 1,
                _ => {}
            }
            check_case(seed, &baseline, &current);
        }
        // Reverting to the baseline yields no changes against the build baseline.
        let reverted = format!("// reverted\n{}", baseline.replace('\n', "\r\n"));
        assert_eq!(diff_source(&baseline, &reverted), DiffOutcome::Unchanged);
    }
    assert!(
        patched_rounds > 50,
        "too few patched rounds: {patched_rounds}"
    );
    assert!(unchanged_rounds > 0, "expected some unchanged rounds");
    assert!(
        seen_kinds.iter().all(|seen| *seen),
        "property test missed patch kinds: {seen_kinds:?}"
    );
}

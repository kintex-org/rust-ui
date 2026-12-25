//! Tailwind-style class parser for `rui-style`.

use std::borrow::Cow;
use std::ops::Range;

use crate::class::{Class, StyleDecl};
use crate::color::{Rgba, ThemeColor};
use crate::condition::Condition;
use crate::diagnostic::{
    Diagnostic, RUI1001_UNKNOWN_CLASS, RUI1002_UNKNOWN_TOKEN, RUI1003_UNKNOWN_VARIANT,
    RUI1004_INVALID_VALUE, RUI1005_EMPTY_CLASS,
};
use crate::intern::{intern_conditions, intern_shadows, intern_str, intern_tracks};
use crate::length::Length;
use crate::prop::{
    AlignContent, AlignItems, AlignSelf, Animation, AnimationMotion, CursorStyle, Display, Easing,
    FlexDirection, FlexWrap, FontStyle, GradientDirection, GridAutoFlow, GridTemplate, GridTrack,
    GridTrackSize, JustifyContent, JustifyItems, JustifySelf, LineHeight, ObjectFit, Overflow,
    Overscroll, PointerEvents, Position, Prop, TextAlign, TextDecoration, TextOverflow,
    TransitionProperties, UserSelect, WhiteSpace,
};
use crate::theme::Theme;

const ALL_TRANSITIONS: TransitionProperties = TransitionProperties::COLOR
    .union(TransitionProperties::OPACITY)
    .union(TransitionProperties::TRANSFORM)
    .union(TransitionProperties::SHADOW);

pub(crate) fn parse_class(source: &str, theme: &Theme) -> Result<Class, Vec<Diagnostic>> {
    if source.trim().is_empty() {
        let diagnostic =
            Diagnostic::new(RUI1005_EMPTY_CLASS, "empty class string", 0..source.len())
                .with_suggestion("flex");
        return Err(vec![diagnostic]);
    }
    let mut decls = Vec::new();
    let mut errors = Vec::new();
    let mut group = false;
    for token in tokenize(source) {
        match parse_token(token.text, token.start, theme) {
            Ok(outcome) => {
                decls.extend(outcome.decls);
                group |= outcome.group;
            }
            Err(mut diagnostics) => errors.append(&mut diagnostics),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Class {
        decls: Cow::Owned(decls),
        source: Cow::Owned(source.to_string()),
        group,
    })
}

struct Token<'a> {
    text: &'a str,
    start: usize,
}

type RawVariants<'a> = Vec<(&'a str, Range<usize>)>;

fn tokenize(source: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    for (index, ch) in source.char_indices() {
        if ch.is_whitespace() {
            if let Some(token_start) = start.take() {
                tokens.push(Token {
                    text: &source[token_start..index],
                    start: token_start,
                });
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(token_start) = start {
        tokens.push(Token {
            text: &source[token_start..],
            start: token_start,
        });
    }
    tokens
}

struct TokenOutcome {
    decls: Vec<StyleDecl>,
    group: bool,
}

fn parse_token(token: &str, base: usize, theme: &Theme) -> Result<TokenOutcome, Vec<Diagnostic>> {
    let (raw_variants, utility, utility_range) = split_variants(token, base);
    let mut errors = Vec::new();
    let mut conditions = Vec::new();
    for (name, span) in &raw_variants {
        match parse_variant(name, span, theme) {
            Ok(condition) => conditions.push(condition),
            Err(diagnostic) => errors.push(diagnostic),
        }
    }
    if utility.is_empty() {
        errors.push(Diagnostic::new(
            RUI1005_EMPTY_CLASS,
            "empty class token",
            base..base + token.len(),
        ));
        return Err(errors);
    }
    match parse_utility(utility, &utility_range, theme) {
        Ok(UtilityKind::Group) => {
            if raw_variants.is_empty() && errors.is_empty() {
                return Ok(TokenOutcome {
                    decls: Vec::new(),
                    group: true,
                });
            }
            errors.push(unknown_class(utility, &utility_range));
        }
        Ok(UtilityKind::Props(props)) => {
            if errors.is_empty() {
                let condition = combine_conditions(conditions);
                let decls = props
                    .into_iter()
                    .map(|prop| StyleDecl::new(condition, prop))
                    .collect();
                return Ok(TokenOutcome {
                    decls,
                    group: false,
                });
            }
        }
        Err(diagnostic) => errors.push(diagnostic),
    }
    Err(errors)
}

fn split_variants(token: &str, base: usize) -> (RawVariants<'_>, &str, Range<usize>) {
    let mut variants = Vec::new();
    let mut last = 0usize;
    let mut bracket_depth = 0i32;
    let mut paren_depth = 0i32;
    for (index, ch) in token.char_indices() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => bracket_depth = (bracket_depth - 1).max(0),
            '(' => paren_depth += 1,
            ')' => paren_depth = (paren_depth - 1).max(0),
            ':' if bracket_depth == 0 && paren_depth == 0 => {
                variants.push((&token[last..index], (base + last)..(base + index + 1)));
                last = index + 1;
            }
            _ => {}
        }
    }
    let utility = &token[last..];
    (variants, utility, (base + last)..(base + token.len()))
}

fn combine_conditions(conditions: Vec<Condition>) -> Condition {
    match conditions.len() {
        0 => Condition::Always,
        1 => conditions[0],
        _ => Condition::All(intern_conditions(&conditions)),
    }
}

fn parse_variant(name: &str, span: &Range<usize>, theme: &Theme) -> Result<Condition, Diagnostic> {
    match name {
        "hover" => Ok(Condition::Hover),
        "focus" => Ok(Condition::Focus),
        "focus-visible" => Ok(Condition::FocusVisible),
        "active" => Ok(Condition::Active),
        "disabled" => Ok(Condition::Disabled),
        "dark" => Ok(Condition::Dark),
        "group-hover" => Ok(Condition::GroupHover),
        "motion-reduce" => Ok(Condition::MotionReduce),
        "exit" => Ok(Condition::Exiting),
        _ => {
            if let Some(min_width) = theme.get_breakpoint(name) {
                return Ok(Condition::MinWidth(min_width));
            }
            if let Some(inner) = name
                .strip_prefix("data-[")
                .and_then(|rest| rest.strip_suffix(']'))
            {
                let Some((key, value)) = inner.split_once('=') else {
                    return Err(invalid_data_variant(name, span));
                };
                let key = key.trim();
                let value = value.trim();
                if key.is_empty() || value.is_empty() {
                    return Err(invalid_data_variant(name, span));
                }
                return Ok(Condition::data(intern_str(key), intern_str(value)));
            }
            let mut candidates: Vec<&str> = vec![
                "hover",
                "focus",
                "focus-visible",
                "active",
                "disabled",
                "dark",
                "group-hover",
                "motion-reduce",
                "exit",
                "data-[state=open]",
            ];
            candidates.extend(theme.breakpoint.keys().map(String::as_str));
            let mut diagnostic = Diagnostic::new(
                RUI1003_UNKNOWN_VARIANT,
                format!("unknown variant `{name}:`"),
                span.clone(),
            );
            if let Some(suggestion) = closest(name, candidates) {
                diagnostic = diagnostic.with_suggestion(format!("{suggestion}:"));
            }
            Err(diagnostic)
        }
    }
}

fn invalid_data_variant(name: &str, span: &Range<usize>) -> Diagnostic {
    Diagnostic::new(
        RUI1003_UNKNOWN_VARIANT,
        format!("invalid data variant `{name}:`"),
        span.clone(),
    )
    .with_suggestion("data-[state=open]:")
}

enum UtilityKind {
    Group,
    Props(Vec<Prop>),
}

fn parse_utility(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<UtilityKind, Diagnostic> {
    if util == "group" {
        return Ok(UtilityKind::Group);
    }
    let (negative, core) = match util.strip_prefix('-') {
        Some(rest) if !rest.is_empty() => (true, rest),
        _ => (false, util),
    };
    let kind = parse_positive(core, span, theme).map_err(|mut diagnostic| {
        if negative && diagnostic.code == RUI1001_UNKNOWN_CLASS {
            diagnostic.message = format!("unknown class `{util}`");
        }
        diagnostic
    })?;
    if !negative {
        return Ok(kind);
    }
    match kind {
        UtilityKind::Group => Err(unknown_class(util, span)),
        UtilityKind::Props(props) => {
            let mut negated = Vec::with_capacity(props.len());
            for prop in props {
                let Some(prop) = negate_prop(prop) else {
                    return Err(invalid_value(
                        util,
                        "negative values are not supported for this utility",
                        span.clone(),
                        Some(core.to_string()),
                    ));
                };
                negated.push(prop);
            }
            Ok(UtilityKind::Props(negated))
        }
    }
}

fn negate_prop(prop: Prop) -> Option<Prop> {
    let negate = |value: Length| -> Option<Length> {
        match value {
            Length::Px(v) => Some(Length::Px(-v)),
            Length::Rem(v) => Some(Length::Rem(-v)),
            Length::Percent(v) => Some(Length::Percent(-v)),
            Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => None,
        }
    };
    match prop {
        Prop::MarginTop(v) => negate(v).map(Prop::MarginTop),
        Prop::MarginRight(v) => negate(v).map(Prop::MarginRight),
        Prop::MarginBottom(v) => negate(v).map(Prop::MarginBottom),
        Prop::MarginLeft(v) => negate(v).map(Prop::MarginLeft),
        Prop::SpaceX(v) => negate(v).map(Prop::SpaceX),
        Prop::SpaceY(v) => negate(v).map(Prop::SpaceY),
        Prop::InsetTop(v) => negate(v).map(Prop::InsetTop),
        Prop::InsetRight(v) => negate(v).map(Prop::InsetRight),
        Prop::InsetBottom(v) => negate(v).map(Prop::InsetBottom),
        Prop::InsetLeft(v) => negate(v).map(Prop::InsetLeft),
        Prop::TranslateX(v) => negate(v).map(Prop::TranslateX),
        Prop::TranslateY(v) => negate(v).map(Prop::TranslateY),
        Prop::ScaleX(v) => Some(Prop::ScaleX(-v)),
        Prop::ScaleY(v) => Some(Prop::ScaleY(-v)),
        Prop::Rotate(v) => Some(Prop::Rotate(-v)),
        Prop::ZIndex(v) => Some(Prop::ZIndex(v.saturating_neg())),
        Prop::Order(v) => Some(Prop::Order(v.saturating_neg())),
        Prop::GridColumnStart(v) => v.checked_neg().map(Prop::GridColumnStart),
        Prop::GridColumnEnd(v) => v.checked_neg().map(Prop::GridColumnEnd),
        Prop::GridRowStart(v) => v.checked_neg().map(Prop::GridRowStart),
        Prop::GridRowEnd(v) => v.checked_neg().map(Prop::GridRowEnd),
        _ => None,
    }
}

fn diagnostic(
    code: &'static str,
    message: String,
    span: Range<usize>,
    suggestion: Option<String>,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(code, message, span);
    if let Some(suggestion) = suggestion {
        diagnostic = diagnostic.with_suggestion(suggestion);
    }
    diagnostic
}

fn invalid_value(
    util: &str,
    reason: &str,
    span: Range<usize>,
    suggestion: Option<String>,
) -> Diagnostic {
    diagnostic(
        RUI1004_INVALID_VALUE,
        format!("invalid value for `{util}`: {reason}"),
        span,
        suggestion,
    )
}

fn invalid_keyword(util: &str, valid: &[&str], span: &Range<usize>) -> Diagnostic {
    let suggestion = closest(util, valid.iter().copied());
    diagnostic(
        RUI1004_INVALID_VALUE,
        format!("invalid value for `{util}`"),
        span.clone(),
        suggestion,
    )
}

fn unknown_class(util: &str, span: &Range<usize>) -> Diagnostic {
    let mut candidates: Vec<&str> = fixed_class_names().to_vec();
    candidates.extend(
        crate::catalog::utility_catalog()
            .iter()
            .map(|entry| entry.example),
    );
    let suggestion = closest(util, candidates);
    diagnostic(
        RUI1001_UNKNOWN_CLASS,
        format!("unknown class `{util}`"),
        span.clone(),
        suggestion,
    )
}

fn closest<'a>(input: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let input_len = input.chars().count();
    if input_len == 0 || input_len > 64 {
        return None;
    }
    let mut best: Option<(usize, &'a str)> = None;
    for candidate in candidates {
        let candidate_len = candidate.chars().count();
        let max_len = input_len.max(candidate_len);
        let limit = (max_len / 3).max(1);
        let distance = levenshtein(input, candidate);
        if distance <= limit && best.is_none_or(|(best_distance, _)| distance < best_distance) {
            best = Some((distance, candidate));
        }
    }
    best.map(|(_, candidate)| candidate.to_string())
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];
    for (i, left) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let cost = usize::from(left != right);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

fn parse_number(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value = trimmed.parse::<f32>().ok()?;
    value.is_finite().then_some(value)
}

fn spacing_length(multiplier: f32, theme: &Theme) -> Length {
    if multiplier == 0.0 {
        return Length::Px(0.0);
    }
    match theme.spacing_base {
        Length::Px(base) => Length::Rem(multiplier * base / 16.0),
        Length::Rem(base) => Length::Rem(multiplier * base),
        Length::Percent(base) => Length::Percent(multiplier * base),
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => {
            Length::Px(multiplier * 4.0)
        }
    }
}

fn bracket_inner(raw: &str) -> Option<&str> {
    raw.strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
}

fn bracket_suggestion(util: &str, replacement: &str) -> String {
    match (util.find('['), util.rfind(']')) {
        (Some(open), Some(close)) if close >= open => {
            format!("{}[{replacement}]{}", &util[..open], &util[close + 1..])
        }
        _ => util.to_string(),
    }
}

fn split_top_level_slash(value: &str) -> (&str, Option<&str>) {
    let mut bracket_depth = 0i32;
    let mut paren_depth = 0i32;
    for (index, ch) in value.char_indices() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => bracket_depth = (bracket_depth - 1).max(0),
            '(' => paren_depth += 1,
            ')' => paren_depth = (paren_depth - 1).max(0),
            '/' if bracket_depth == 0 && paren_depth == 0 => {
                return (&value[..index], Some(&value[index + 1..]));
            }
            _ => {}
        }
    }
    (value, None)
}

#[derive(Clone, Copy)]
struct SpacingOpts {
    allow_auto: bool,
    allow_full: bool,
    allow_screen: bool,
    allow_fraction: bool,
    allow_intrinsic: bool,
    allow_named: bool,
}

impl SpacingOpts {
    const fn spacing() -> Self {
        Self {
            allow_auto: false,
            allow_full: false,
            allow_screen: false,
            allow_fraction: false,
            allow_intrinsic: false,
            allow_named: true,
        }
    }

    const fn margin() -> Self {
        Self {
            allow_auto: true,
            ..Self::spacing()
        }
    }

    const fn size() -> Self {
        Self {
            allow_auto: true,
            allow_full: true,
            allow_screen: true,
            allow_fraction: true,
            allow_intrinsic: true,
            allow_named: true,
        }
    }

    const fn inset() -> Self {
        Self {
            allow_auto: true,
            allow_full: true,
            allow_fraction: true,
            allow_screen: false,
            allow_intrinsic: false,
            allow_named: true,
        }
    }

    const fn translate() -> Self {
        Self {
            allow_auto: false,
            allow_full: true,
            allow_screen: false,
            allow_fraction: true,
            allow_intrinsic: false,
            allow_named: true,
        }
    }

    const fn basis() -> Self {
        Self {
            allow_auto: true,
            allow_full: true,
            allow_screen: false,
            allow_fraction: true,
            allow_intrinsic: false,
            allow_named: true,
        }
    }
}

fn parse_spacing_value(
    raw: &str,
    theme: &Theme,
    span: &Range<usize>,
    util: &str,
    opts: SpacingOpts,
) -> Result<Length, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing value",
            span.clone(),
            Some(format!("{util}4")),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "372px")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        let keyword = match trimmed {
            "auto" if opts.allow_auto => Some(Length::Auto),
            "min" | "min-content" if opts.allow_intrinsic => Some(Length::MinContent),
            "max" | "max-content" if opts.allow_intrinsic => Some(Length::MaxContent),
            "fit" | "fit-content" if opts.allow_intrinsic => Some(Length::FitContent),
            _ => None,
        };
        if let Some(length) = keyword {
            return Ok(length);
        }
        if trimmed == "auto"
            || trimmed == "min"
            || trimmed == "max"
            || trimmed == "fit"
            || trimmed == "min-content"
            || trimmed == "max-content"
            || trimmed == "fit-content"
        {
            return Err(invalid_value(
                util,
                "value keyword is not valid for this utility",
                span.clone(),
                None,
            ));
        }
        return crate::theme_io::parse_css_length(trimmed).map_err(|_| {
            invalid_value(
                util,
                "invalid length",
                span.clone(),
                Some(bracket_suggestion(util, "372px")),
            )
        });
    }
    if raw.contains('[') || raw.contains(']') {
        return Err(invalid_value(
            util,
            "invalid bracket syntax",
            span.clone(),
            Some(util.to_string()),
        ));
    }
    match raw {
        "px" => return Ok(Length::Px(1.0)),
        "auto" if opts.allow_auto => return Ok(Length::Auto),
        "full" if opts.allow_full => return Ok(Length::Percent(100.0)),
        "screen" if opts.allow_screen => return Ok(Length::Percent(100.0)),
        "min" | "min-content" if opts.allow_intrinsic => return Ok(Length::MinContent),
        "max" | "max-content" if opts.allow_intrinsic => return Ok(Length::MaxContent),
        "fit" | "fit-content" if opts.allow_intrinsic => return Ok(Length::FitContent),
        _ => {}
    }
    if matches!(
        raw,
        "auto"
            | "full"
            | "screen"
            | "min"
            | "max"
            | "fit"
            | "min-content"
            | "max-content"
            | "fit-content"
    ) {
        return Err(invalid_value(
            util,
            "value keyword is not valid for this utility",
            span.clone(),
            None,
        ));
    }
    if raw.contains('/') {
        if !opts.allow_fraction {
            return Err(invalid_value(
                util,
                "fractions are not valid for this utility",
                span.clone(),
                None,
            ));
        }
        let Some((numerator, denominator)) = raw.split_once('/') else {
            return Err(invalid_value(util, "invalid fraction", span.clone(), None));
        };
        let (Some(numerator), Some(denominator)) =
            (parse_number(numerator), parse_number(denominator))
        else {
            return Err(invalid_value(util, "invalid fraction", span.clone(), None));
        };
        if denominator == 0.0 {
            return Err(invalid_value(
                util,
                "fraction denominator must not be zero",
                span.clone(),
                None,
            ));
        }
        let percent = numerator / denominator * 100.0;
        if percent.is_finite() {
            return Ok(Length::Percent(percent));
        }
        return Err(invalid_value(util, "invalid fraction", span.clone(), None));
    }
    if let Some(multiplier) = parse_number(raw) {
        if multiplier < 0.0 {
            return Err(invalid_value(
                util,
                "negative spacing value",
                span.clone(),
                None,
            ));
        }
        return Ok(spacing_length(multiplier, theme));
    }
    if opts.allow_named
        && let Some(length) = theme.get_spacing(raw)
    {
        return Ok(length);
    }
    let mut candidates: Vec<&str> = theme.spacing.keys().map(String::as_str).collect();
    candidates.extend_from_slice(&["px", "auto", "full", "screen", "min", "max", "fit"]);
    let suggestion = closest(raw, candidates);
    Err(diagnostic(
        RUI1002_UNKNOWN_TOKEN,
        format!("unknown spacing token `{raw}` in `{util}`"),
        span.clone(),
        suggestion,
    ))
}

fn parse_color_token(
    raw: &str,
    theme: &Theme,
    util: &str,
    span: &Range<usize>,
    kind: &str,
) -> Result<ThemeColor, Diagnostic> {
    let (base, opacity_raw) = split_top_level_slash(raw);
    if base.is_empty() {
        return Err(invalid_value(util, "missing color", span.clone(), None));
    }
    let color = if base.starts_with('[') {
        let Some(inner) = bracket_inner(base) else {
            return Err(invalid_value(
                util,
                "invalid color",
                span.clone(),
                Some(bracket_suggestion(util, "#0b0b0f")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        match Rgba::parse(cleaned.trim()) {
            Ok(rgba) => ThemeColor::same(rgba),
            Err(_) => {
                return Err(invalid_value(
                    util,
                    "invalid color",
                    span.clone(),
                    Some(bracket_suggestion(util, "#0b0b0f")),
                ));
            }
        }
    } else if base.contains('[') || base.contains(']') {
        return Err(invalid_value(
            util,
            "invalid color",
            span.clone(),
            Some(bracket_suggestion(util, "#0b0b0f")),
        ));
    } else if let Some(color) = theme.get_color(base) {
        color
    } else {
        let candidates: Vec<&str> = theme.color.keys().map(String::as_str).collect();
        return Err(diagnostic(
            RUI1002_UNKNOWN_TOKEN,
            format!("unknown {kind} token `{base}` in `{util}`"),
            span.clone(),
            closest(base, candidates),
        ));
    };
    let Some(opacity_raw) = opacity_raw else {
        return Ok(color);
    };
    let factor = color_opacity_factor(opacity_raw, util, span)?;
    let apply = |channel: Rgba| channel.with_alpha((channel.a * factor).clamp(0.0, 1.0));
    Ok(ThemeColor::new(apply(color.light), apply(color.dark)))
}

fn color_opacity_factor(raw: &str, util: &str, span: &Range<usize>) -> Result<f32, Diagnostic> {
    let suggestion = || {
        let base = util.rsplit_once('/').map_or(util, |(base, _)| base);
        Some(format!("{base}/50"))
    };
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "invalid opacity",
                span.clone(),
                suggestion(),
            ));
        };
        let trimmed = inner.trim();
        let factor = if let Some(percent) = trimmed.strip_suffix('%') {
            parse_number(percent).map(|value| value / 100.0)
        } else {
            parse_number(trimmed)
        };
        return match factor {
            Some(value) if (0.0..=1.0).contains(&value) => Ok(value),
            _ => Err(invalid_value(
                util,
                "opacity must be between 0 and 1 or a percentage",
                span.clone(),
                suggestion(),
            )),
        };
    }
    match parse_number(raw) {
        Some(value) if (0.0..=100.0).contains(&value) => Ok(value / 100.0),
        _ => Err(invalid_value(
            util,
            "opacity must be between 0 and 100",
            span.clone(),
            suggestion(),
        )),
    }
}

fn fixed_class_names() -> &'static [&'static str] {
    &[
        "block",
        "inline",
        "inline-block",
        "flex",
        "inline-flex",
        "grid",
        "inline-grid",
        "hidden",
        "static",
        "relative",
        "absolute",
        "fixed",
        "sticky",
        "flex-row",
        "flex-row-reverse",
        "flex-col",
        "flex-col-reverse",
        "flex-wrap",
        "flex-wrap-reverse",
        "flex-nowrap",
        "flex-1",
        "flex-auto",
        "flex-initial",
        "flex-none",
        "grow",
        "grow-0",
        "shrink",
        "shrink-0",
        "overflow-auto",
        "overflow-hidden",
        "overflow-scroll",
        "overflow-visible",
        "overscroll-auto",
        "overscroll-contain",
        "overscroll-none",
        "truncate",
        "underline",
        "line-through",
        "no-underline",
        "italic",
        "not-italic",
        "whitespace-normal",
        "whitespace-nowrap",
        "whitespace-pre",
        "whitespace-pre-wrap",
        "whitespace-pre-line",
        "text-left",
        "text-center",
        "text-right",
        "text-justify",
        "text-ellipsis",
        "text-clip",
        "select-none",
        "select-text",
        "select-all",
        "select-auto",
        "pointer-events-none",
        "pointer-events-auto",
        "group",
        "border",
        "rounded",
        "ring",
        "outline",
        "shadow",
        "transition",
        "duration-150",
        "ease-out",
        "animate-spin",
        "animate-in",
        "animate-out",
        "fade-in-0",
        "fade-out-0",
        "zoom-in-95",
        "zoom-out-95",
        "slide-in-from-top-2",
        "slide-out-to-top-2",
        "cursor-pointer",
        "space-x-4",
        "gap-4",
        "p-4",
        "m-4",
        "w-full",
        "h-full",
        "size-4",
        "text-sm",
        "bg-primary",
        "from-primary",
        "to-primary",
        "via-muted",
        "opacity-50",
        "blur-md",
        "scale-100",
        "rotate-45",
        "translate-x-2",
        "grid-cols-3",
        "grid-rows-2",
        "col-span-2",
        "row-span-2",
        "col-start-1",
        "row-start-1",
        "space-y-2",
        "font-sans",
        "leading-none",
        "tracking-normal",
        "line-clamp-2",
        "rounded-lg",
    ]
}

fn fixed_props(util: &str) -> Option<Vec<Prop>> {
    let props = match util {
        "block" => vec![Prop::Display(Display::Block)],
        "inline" => vec![Prop::Display(Display::Inline)],
        "inline-block" => vec![Prop::Display(Display::InlineBlock)],
        "flex" => vec![Prop::Display(Display::Flex)],
        "inline-flex" => vec![Prop::Display(Display::InlineFlex)],
        "grid" => vec![Prop::Display(Display::Grid)],
        "inline-grid" => vec![Prop::Display(Display::InlineGrid)],
        "hidden" => vec![Prop::Display(Display::None)],
        "static" => vec![Prop::Position(Position::Static)],
        "relative" => vec![Prop::Position(Position::Relative)],
        "absolute" => vec![Prop::Position(Position::Absolute)],
        "fixed" => vec![Prop::Position(Position::Fixed)],
        "sticky" => vec![Prop::Position(Position::Sticky)],
        "flex-row" => vec![Prop::FlexDirection(FlexDirection::Row)],
        "flex-row-reverse" => vec![Prop::FlexDirection(FlexDirection::RowReverse)],
        "flex-col" => vec![Prop::FlexDirection(FlexDirection::Column)],
        "flex-col-reverse" => vec![Prop::FlexDirection(FlexDirection::ColumnReverse)],
        "flex-wrap" => vec![Prop::FlexWrap(FlexWrap::Wrap)],
        "flex-wrap-reverse" => vec![Prop::FlexWrap(FlexWrap::WrapReverse)],
        "flex-nowrap" => vec![Prop::FlexWrap(FlexWrap::NoWrap)],
        "flex-1" => vec![
            Prop::FlexGrow(1.0),
            Prop::FlexShrink(1.0),
            Prop::FlexBasis(Length::Percent(0.0)),
        ],
        "flex-auto" => vec![
            Prop::FlexGrow(1.0),
            Prop::FlexShrink(1.0),
            Prop::FlexBasis(Length::Auto),
        ],
        "flex-initial" => vec![
            Prop::FlexGrow(0.0),
            Prop::FlexShrink(1.0),
            Prop::FlexBasis(Length::Auto),
        ],
        "flex-none" => vec![
            Prop::FlexGrow(0.0),
            Prop::FlexShrink(0.0),
            Prop::FlexBasis(Length::Auto),
        ],
        "grow" => vec![Prop::FlexGrow(1.0)],
        "grow-0" => vec![Prop::FlexGrow(0.0)],
        "shrink" => vec![Prop::FlexShrink(1.0)],
        "shrink-0" => vec![Prop::FlexShrink(0.0)],
        "overflow-auto" => vec![
            Prop::OverflowX(Overflow::Auto),
            Prop::OverflowY(Overflow::Auto),
        ],
        "overflow-hidden" => vec![
            Prop::OverflowX(Overflow::Hidden),
            Prop::OverflowY(Overflow::Hidden),
        ],
        "overflow-scroll" => vec![
            Prop::OverflowX(Overflow::Scroll),
            Prop::OverflowY(Overflow::Scroll),
        ],
        "overflow-visible" => vec![
            Prop::OverflowX(Overflow::Visible),
            Prop::OverflowY(Overflow::Visible),
        ],
        "truncate" => vec![
            Prop::TextOverflow(TextOverflow::Ellipsis),
            Prop::WhiteSpace(WhiteSpace::NoWrap),
            Prop::OverflowX(Overflow::Hidden),
            Prop::OverflowY(Overflow::Hidden),
        ],
        "underline" => vec![Prop::TextDecoration(TextDecoration::Underline)],
        "line-through" => vec![Prop::TextDecoration(TextDecoration::LineThrough)],
        "no-underline" => vec![Prop::TextDecoration(TextDecoration::None)],
        "italic" => vec![Prop::FontStyle(FontStyle::Italic)],
        "not-italic" => vec![Prop::FontStyle(FontStyle::Normal)],
        "whitespace-normal" => vec![Prop::WhiteSpace(WhiteSpace::Normal)],
        "whitespace-nowrap" => vec![Prop::WhiteSpace(WhiteSpace::NoWrap)],
        "whitespace-pre" => vec![Prop::WhiteSpace(WhiteSpace::Pre)],
        "whitespace-pre-wrap" => vec![Prop::WhiteSpace(WhiteSpace::PreWrap)],
        "whitespace-pre-line" => vec![Prop::WhiteSpace(WhiteSpace::PreLine)],
        "text-left" | "text-start" => vec![Prop::TextAlign(TextAlign::Left)],
        "text-center" => vec![Prop::TextAlign(TextAlign::Center)],
        "text-right" | "text-end" => vec![Prop::TextAlign(TextAlign::Right)],
        "text-justify" => vec![Prop::TextAlign(TextAlign::Justify)],
        "text-ellipsis" => vec![Prop::TextOverflow(TextOverflow::Ellipsis)],
        "text-clip" => vec![Prop::TextOverflow(TextOverflow::Clip)],
        "select-none" => vec![Prop::UserSelect(UserSelect::None)],
        "select-text" => vec![Prop::UserSelect(UserSelect::Text)],
        "select-all" => vec![Prop::UserSelect(UserSelect::All)],
        "select-auto" => vec![Prop::UserSelect(UserSelect::Auto)],
        "pointer-events-none" => vec![Prop::PointerEvents(PointerEvents::None)],
        "pointer-events-auto" => vec![Prop::PointerEvents(PointerEvents::Auto)],
        "aspect-auto" => vec![Prop::ClearAspectRatio],
        "aspect-square" => vec![Prop::AspectRatio(1.0)],
        "aspect-video" => vec![Prop::AspectRatio(16.0 / 9.0)],
        "line-clamp-none" => vec![Prop::ClearLineClamp],
        "bg-none" => vec![Prop::ClearGradient],
        "animate-none" => vec![Prop::ClearAnimation],
        "col-auto" => vec![Prop::ClearGridColumnStart, Prop::ClearGridColumnEnd],
        "row-auto" => vec![Prop::ClearGridRowStart, Prop::ClearGridRowEnd],
        "border" => vec![
            Prop::BorderTopWidth(Length::px(1.0)),
            Prop::BorderRightWidth(Length::px(1.0)),
            Prop::BorderBottomWidth(Length::px(1.0)),
            Prop::BorderLeftWidth(Length::px(1.0)),
        ],
        "border-none" => vec![
            Prop::BorderTopWidth(Length::px(0.0)),
            Prop::BorderRightWidth(Length::px(0.0)),
            Prop::BorderBottomWidth(Length::px(0.0)),
            Prop::BorderLeftWidth(Length::px(0.0)),
        ],
        "border-t" => vec![Prop::BorderTopWidth(Length::px(1.0))],
        "border-r" => vec![Prop::BorderRightWidth(Length::px(1.0))],
        "border-b" => vec![Prop::BorderBottomWidth(Length::px(1.0))],
        "border-l" => vec![Prop::BorderLeftWidth(Length::px(1.0))],
        "border-x" => vec![
            Prop::BorderLeftWidth(Length::px(1.0)),
            Prop::BorderRightWidth(Length::px(1.0)),
        ],
        "border-y" => vec![
            Prop::BorderTopWidth(Length::px(1.0)),
            Prop::BorderBottomWidth(Length::px(1.0)),
        ],
        "rounded" => vec![
            Prop::BorderTopLeftRadius(Length::Px(4.0)),
            Prop::BorderTopRightRadius(Length::Px(4.0)),
            Prop::BorderBottomRightRadius(Length::Px(4.0)),
            Prop::BorderBottomLeftRadius(Length::Px(4.0)),
        ],
        "ring" => vec![Prop::RingWidth(Length::px(1.0))],
        "outline" => vec![Prop::OutlineWidth(Length::px(1.0))],
        "outline-none" | "outline-hidden" => vec![Prop::OutlineWidth(Length::px(0.0))],
        "blur" => vec![Prop::Blur(Length::px(8.0))],
        "backdrop-blur" => vec![Prop::BackdropBlur(Length::px(8.0))],
        "transition" | "transition-all" => vec![Prop::TransitionProperties(ALL_TRANSITIONS)],
        "transition-none" => vec![Prop::TransitionProperties(TransitionProperties::NONE)],
        "transition-colors" => vec![Prop::TransitionProperties(TransitionProperties::COLOR)],
        "transition-opacity" => vec![Prop::TransitionProperties(TransitionProperties::OPACITY)],
        "transition-shadow" => vec![Prop::TransitionProperties(TransitionProperties::SHADOW)],
        "transition-layout" => vec![Prop::TransitionProperties(TransitionProperties::LAYOUT)],
        "transition-transform" => {
            vec![Prop::TransitionProperties(TransitionProperties::TRANSFORM)]
        }
        _ => return None,
    };
    Some(props)
}

fn parse_positive(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<UtilityKind, Diagnostic> {
    if let Some(props) = fixed_props(util) {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_box_spacing(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_sizing(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_layout(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_typography(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_background(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_border_family(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_effects(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_transforms(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_animation_motion(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_transition(util, span, theme)? {
        return Ok(UtilityKind::Props(props));
    }
    if let Some(props) = parse_interaction(util, span)? {
        return Ok(UtilityKind::Props(props));
    }
    Err(unknown_class(util, span))
}

fn parse_choice<T: Copy>(
    util: &str,
    rest: &str,
    prefix: &str,
    choices: &[(&str, T)],
    span: &Range<usize>,
) -> Result<T, Diagnostic> {
    if let Some((_, value)) = choices.iter().find(|(key, _)| *key == rest) {
        return Ok(*value);
    }
    let valid: Vec<String> = choices
        .iter()
        .map(|(key, _)| format!("{prefix}{key}"))
        .collect();
    let suggestion = closest(util, valid.iter().map(String::as_str));
    Err(diagnostic(
        RUI1004_INVALID_VALUE,
        format!("invalid value for `{util}`"),
        span.clone(),
        suggestion,
    ))
}

fn parse_box_spacing(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(rest) = util.strip_prefix("px-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![
            Prop::PaddingLeft(value),
            Prop::PaddingRight(value),
        ]));
    }
    if let Some(rest) = util.strip_prefix("py-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![
            Prop::PaddingTop(value),
            Prop::PaddingBottom(value),
        ]));
    }
    if let Some(rest) = util.strip_prefix("pt-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::PaddingTop(value)]));
    }
    if let Some(rest) = util.strip_prefix("pr-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::PaddingRight(value)]));
    }
    if let Some(rest) = util.strip_prefix("pb-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::PaddingBottom(value)]));
    }
    if let Some(rest) = util.strip_prefix("pl-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::PaddingLeft(value)]));
    }
    if let Some(rest) = util.strip_prefix("ps-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::PaddingLeft(value)]));
    }
    if let Some(rest) = util.strip_prefix("pe-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::PaddingRight(value)]));
    }
    if let Some(rest) = util.strip_prefix("p-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![
            Prop::PaddingTop(value),
            Prop::PaddingRight(value),
            Prop::PaddingBottom(value),
            Prop::PaddingLeft(value),
        ]));
    }
    if let Some(rest) = util.strip_prefix("mx-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![
            Prop::MarginLeft(value),
            Prop::MarginRight(value),
        ]));
    }
    if let Some(rest) = util.strip_prefix("my-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![
            Prop::MarginTop(value),
            Prop::MarginBottom(value),
        ]));
    }
    if let Some(rest) = util.strip_prefix("mt-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![Prop::MarginTop(value)]));
    }
    if let Some(rest) = util.strip_prefix("mr-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![Prop::MarginRight(value)]));
    }
    if let Some(rest) = util.strip_prefix("mb-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![Prop::MarginBottom(value)]));
    }
    if let Some(rest) = util.strip_prefix("ml-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![Prop::MarginLeft(value)]));
    }
    if let Some(rest) = util.strip_prefix("ms-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![Prop::MarginLeft(value)]));
    }
    if let Some(rest) = util.strip_prefix("me-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![Prop::MarginRight(value)]));
    }
    if let Some(rest) = util.strip_prefix("m-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::margin())?;
        return Ok(Some(vec![
            Prop::MarginTop(value),
            Prop::MarginRight(value),
            Prop::MarginBottom(value),
            Prop::MarginLeft(value),
        ]));
    }
    Ok(None)
}

fn parse_sizing(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(rest) = util.strip_prefix("min-w-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::size())?;
        return Ok(Some(vec![Prop::MinWidth(value)]));
    }
    if let Some(rest) = util.strip_prefix("max-w-") {
        let value = match max_width_named(rest) {
            Some(length) => length,
            None => parse_spacing_value(rest, theme, span, util, SpacingOpts::size())?,
        };
        return Ok(Some(vec![Prop::MaxWidth(value)]));
    }
    if let Some(rest) = util.strip_prefix("min-h-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::size())?;
        return Ok(Some(vec![Prop::MinHeight(value)]));
    }
    if let Some(rest) = util.strip_prefix("max-h-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::size())?;
        return Ok(Some(vec![Prop::MaxHeight(value)]));
    }
    if let Some(rest) = util.strip_prefix("size-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::size())?;
        return Ok(Some(vec![Prop::Width(value), Prop::Height(value)]));
    }
    if let Some(rest) = util.strip_prefix("w-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::size())?;
        return Ok(Some(vec![Prop::Width(value)]));
    }
    if let Some(rest) = util.strip_prefix("h-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::size())?;
        return Ok(Some(vec![Prop::Height(value)]));
    }
    if let Some(rest) = util.strip_prefix("aspect-") {
        let ratio = parse_aspect_ratio(rest, util, span)?;
        return Ok(Some(vec![Prop::AspectRatio(ratio)]));
    }
    Ok(None)
}

fn max_width_named(raw: &str) -> Option<Length> {
    let rem = match raw {
        "xs" => 20.0,
        "sm" => 24.0,
        "md" => 28.0,
        "lg" => 32.0,
        "xl" => 36.0,
        "2xl" => 42.0,
        "3xl" => 48.0,
        "4xl" => 56.0,
        "5xl" => 64.0,
        "6xl" => 72.0,
        "7xl" => 80.0,
        _ => return None,
    };
    Some(Length::Rem(rem))
}

fn parse_aspect_ratio(raw: &str, util: &str, span: &Range<usize>) -> Result<f32, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing aspect ratio",
            span.clone(),
            Some("aspect-video".to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "16/9")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if let Some((numerator, denominator)) = trimmed.split_once('/')
            && let (Some(numerator), Some(denominator)) =
                (parse_number(numerator), parse_number(denominator))
            && numerator > 0.0
            && denominator > 0.0
        {
            return Ok(numerator / denominator);
        } else if let Some(ratio) = parse_number(trimmed)
            && ratio > 0.0
        {
            return Ok(ratio);
        }
        return Err(invalid_value(
            util,
            "invalid aspect ratio",
            span.clone(),
            Some(bracket_suggestion(util, "16/9")),
        ));
    }
    if let Some((numerator, denominator)) = raw.split_once('/') {
        if let (Some(numerator), Some(denominator)) =
            (parse_number(numerator), parse_number(denominator))
            && numerator > 0.0
            && denominator > 0.0
        {
            return Ok(numerator / denominator);
        }
        return Err(invalid_value(
            util,
            "invalid aspect ratio",
            span.clone(),
            Some("aspect-video".to_string()),
        ));
    }
    if let Some(ratio) = parse_number(raw)
        && ratio > 0.0
    {
        return Ok(ratio);
    }
    Err(invalid_value(
        util,
        "invalid aspect ratio",
        span.clone(),
        Some("aspect-video".to_string()),
    ))
}

fn parse_layout(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    const OVERFLOW_VALUES: &[(&str, Overflow)] = &[
        ("auto", Overflow::Auto),
        ("hidden", Overflow::Hidden),
        ("scroll", Overflow::Scroll),
        ("visible", Overflow::Visible),
    ];
    if let Some(rest) = util.strip_prefix("overflow-x-") {
        let value = parse_choice(util, rest, "overflow-x-", OVERFLOW_VALUES, span)?;
        return Ok(Some(vec![Prop::OverflowX(value)]));
    }
    if let Some(rest) = util.strip_prefix("overflow-y-") {
        let value = parse_choice(util, rest, "overflow-y-", OVERFLOW_VALUES, span)?;
        return Ok(Some(vec![Prop::OverflowY(value)]));
    }
    if let Some(rest) = util.strip_prefix("overflow-") {
        let value = parse_choice(util, rest, "overflow-", OVERFLOW_VALUES, span)?;
        return Ok(Some(vec![Prop::OverflowX(value), Prop::OverflowY(value)]));
    }
    const OVERSCROLL_VALUES: &[(&str, Overscroll)] = &[
        ("auto", Overscroll::Auto),
        ("contain", Overscroll::Contain),
        ("none", Overscroll::None),
    ];
    if let Some(rest) = util.strip_prefix("overscroll-x-") {
        let value = parse_choice(util, rest, "overscroll-x-", OVERSCROLL_VALUES, span)?;
        return Ok(Some(vec![Prop::OverscrollX(value)]));
    }
    if let Some(rest) = util.strip_prefix("overscroll-y-") {
        let value = parse_choice(util, rest, "overscroll-y-", OVERSCROLL_VALUES, span)?;
        return Ok(Some(vec![Prop::OverscrollY(value)]));
    }
    if let Some(rest) = util.strip_prefix("overscroll-") {
        let value = parse_choice(util, rest, "overscroll-", OVERSCROLL_VALUES, span)?;
        return Ok(Some(vec![
            Prop::OverscrollX(value),
            Prop::OverscrollY(value),
        ]));
    }
    if let Some(rest) = util.strip_prefix("z-") {
        let value = parse_z_index(rest, util, span)?;
        return Ok(Some(vec![Prop::ZIndex(value)]));
    }
    if let Some(rest) = util.strip_prefix("inset-x-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::inset())?;
        return Ok(Some(vec![Prop::InsetLeft(value), Prop::InsetRight(value)]));
    }
    if let Some(rest) = util.strip_prefix("inset-y-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::inset())?;
        return Ok(Some(vec![Prop::InsetTop(value), Prop::InsetBottom(value)]));
    }
    if let Some(rest) = util.strip_prefix("inset-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::inset())?;
        return Ok(Some(vec![
            Prop::InsetTop(value),
            Prop::InsetRight(value),
            Prop::InsetBottom(value),
            Prop::InsetLeft(value),
        ]));
    }
    if let Some(rest) = util.strip_prefix("top-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::inset())?;
        return Ok(Some(vec![Prop::InsetTop(value)]));
    }
    if let Some(rest) = util.strip_prefix("right-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::inset())?;
        return Ok(Some(vec![Prop::InsetRight(value)]));
    }
    if let Some(rest) = util.strip_prefix("bottom-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::inset())?;
        return Ok(Some(vec![Prop::InsetBottom(value)]));
    }
    if let Some(rest) = util.strip_prefix("left-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::inset())?;
        return Ok(Some(vec![Prop::InsetLeft(value)]));
    }
    if let Some(rest) = util.strip_prefix("items-") {
        let value = parse_choice(
            util,
            rest,
            "items-",
            &[
                ("start", AlignItems::FlexStart),
                ("end", AlignItems::FlexEnd),
                ("center", AlignItems::Center),
                ("baseline", AlignItems::Baseline),
                ("stretch", AlignItems::Stretch),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::AlignItems(value)]));
    }
    if let Some(rest) = util.strip_prefix("self-") {
        let value = parse_choice(
            util,
            rest,
            "self-",
            &[
                ("auto", AlignSelf::Auto),
                ("start", AlignSelf::FlexStart),
                ("end", AlignSelf::FlexEnd),
                ("center", AlignSelf::Center),
                ("baseline", AlignSelf::Baseline),
                ("stretch", AlignSelf::Stretch),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::AlignSelf(value)]));
    }
    if let Some(rest) = util.strip_prefix("justify-items-") {
        let value = parse_choice(
            util,
            rest,
            "justify-items-",
            &[
                ("start", JustifyItems::Start),
                ("end", JustifyItems::End),
                ("center", JustifyItems::Center),
                ("stretch", JustifyItems::Stretch),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::JustifyItems(value)]));
    }
    if let Some(rest) = util.strip_prefix("justify-self-") {
        let value = parse_choice(
            util,
            rest,
            "justify-self-",
            &[
                ("auto", JustifySelf::Auto),
                ("start", JustifySelf::Start),
                ("end", JustifySelf::End),
                ("center", JustifySelf::Center),
                ("stretch", JustifySelf::Stretch),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::JustifySelf(value)]));
    }
    if let Some(rest) = util.strip_prefix("justify-") {
        let value = parse_choice(
            util,
            rest,
            "justify-",
            &[
                ("start", JustifyContent::FlexStart),
                ("end", JustifyContent::FlexEnd),
                ("center", JustifyContent::Center),
                ("between", JustifyContent::SpaceBetween),
                ("around", JustifyContent::SpaceAround),
                ("evenly", JustifyContent::SpaceEvenly),
                ("normal", JustifyContent::FlexStart),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::JustifyContent(value)]));
    }
    if let Some(rest) = util.strip_prefix("content-") {
        let value = parse_choice(
            util,
            rest,
            "content-",
            &[
                ("start", AlignContent::FlexStart),
                ("end", AlignContent::FlexEnd),
                ("center", AlignContent::Center),
                ("between", AlignContent::SpaceBetween),
                ("around", AlignContent::SpaceAround),
                ("evenly", AlignContent::SpaceEvenly),
                ("stretch", AlignContent::Stretch),
                ("normal", AlignContent::Stretch),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::AlignContent(value)]));
    }
    if let Some(rest) = util.strip_prefix("order-") {
        let value = parse_order(rest, util, span)?;
        return Ok(Some(vec![Prop::Order(value)]));
    }
    if let Some(rest) = util.strip_prefix("gap-x-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::ColumnGap(value)]));
    }
    if let Some(rest) = util.strip_prefix("gap-y-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::RowGap(value)]));
    }
    if let Some(rest) = util.strip_prefix("gap-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::RowGap(value), Prop::ColumnGap(value)]));
    }
    if let Some(rest) = util.strip_prefix("space-x-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::SpaceX(value)]));
    }
    if let Some(rest) = util.strip_prefix("space-y-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::spacing())?;
        return Ok(Some(vec![Prop::SpaceY(value)]));
    }
    if let Some(rest) = util.strip_prefix("basis-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::basis())?;
        return Ok(Some(vec![Prop::FlexBasis(value)]));
    }
    if let Some(rest) = util.strip_prefix("grid-flow-") {
        let value = parse_choice(
            util,
            rest,
            "grid-flow-",
            &[
                ("row", GridAutoFlow::Row),
                ("col", GridAutoFlow::Column),
                ("row-dense", GridAutoFlow::RowDense),
                ("col-dense", GridAutoFlow::ColumnDense),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::GridAutoFlow(value)]));
    }
    if let Some(rest) = util.strip_prefix("grid-cols-") {
        let template = parse_grid_template(rest, util, span, "grid-cols-")?;
        return Ok(Some(vec![Prop::GridColumns(template)]));
    }
    if let Some(rest) = util.strip_prefix("grid-rows-") {
        let template = parse_grid_template(rest, util, span, "grid-rows-")?;
        return Ok(Some(vec![Prop::GridRows(template)]));
    }
    if let Some(rest) = util.strip_prefix("col-span-") {
        let value = parse_grid_span(rest, util, span, "col-span-2")?;
        return Ok(Some(vec![Prop::GridColumnSpan(value)]));
    }
    if let Some(rest) = util.strip_prefix("row-span-") {
        let value = parse_grid_span(rest, util, span, "row-span-2")?;
        return Ok(Some(vec![Prop::GridRowSpan(value)]));
    }
    if let Some(rest) = util.strip_prefix("col-start-") {
        if rest == "auto" {
            return Ok(Some(vec![Prop::ClearGridColumnStart]));
        }
        let value = parse_grid_line(rest, util, span, "col-start-1")?;
        return Ok(Some(vec![Prop::GridColumnStart(value)]));
    }
    if let Some(rest) = util.strip_prefix("col-end-") {
        if rest == "auto" {
            return Ok(Some(vec![Prop::ClearGridColumnEnd]));
        }
        let value = parse_grid_line(rest, util, span, "col-end-3")?;
        return Ok(Some(vec![Prop::GridColumnEnd(value)]));
    }
    if let Some(rest) = util.strip_prefix("row-start-") {
        if rest == "auto" {
            return Ok(Some(vec![Prop::ClearGridRowStart]));
        }
        let value = parse_grid_line(rest, util, span, "row-start-1")?;
        return Ok(Some(vec![Prop::GridRowStart(value)]));
    }
    if let Some(rest) = util.strip_prefix("row-end-") {
        if rest == "auto" {
            return Ok(Some(vec![Prop::ClearGridRowEnd]));
        }
        let value = parse_grid_line(rest, util, span, "row-end-3")?;
        return Ok(Some(vec![Prop::GridRowEnd(value)]));
    }
    if let Some(rest) = util.strip_prefix("object-") {
        let value = parse_choice(
            util,
            rest,
            "object-",
            &[
                ("contain", ObjectFit::Contain),
                ("cover", ObjectFit::Cover),
                ("fill", ObjectFit::Fill),
                ("none", ObjectFit::None),
                ("scale-down", ObjectFit::ScaleDown),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::ObjectFit(value)]));
    }
    Ok(None)
}

fn parse_z_index(raw: &str, util: &str, span: &Range<usize>) -> Result<i32, Diagnostic> {
    let text = bracket_inner(raw).map_or(raw, str::trim);
    if raw.starts_with('[') && bracket_inner(raw).is_none() {
        return Err(invalid_value(
            util,
            "unclosed bracket",
            span.clone(),
            Some("z-10".to_string()),
        ));
    }
    text.parse::<i32>().map_err(|_| {
        invalid_value(
            util,
            "invalid z-index",
            span.clone(),
            Some("z-10".to_string()),
        )
    })
}

fn parse_order(raw: &str, util: &str, span: &Range<usize>) -> Result<i32, Diagnostic> {
    match raw {
        "first" => return Ok(-9999),
        "last" => return Ok(9999),
        "none" => return Ok(0),
        _ => {}
    }
    let text = if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some("order-2".to_string()),
            ));
        };
        inner.trim()
    } else {
        raw
    };
    text.parse::<i32>().map_err(|_| {
        invalid_value(
            util,
            "invalid order",
            span.clone(),
            Some("order-2".to_string()),
        )
    })
}

fn parse_grid_template(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    prefix: &str,
) -> Result<GridTemplate, Diagnostic> {
    if raw == "none" {
        return Ok(GridTemplate::None);
    }
    let fallback = format!("{prefix}3");
    let bracket_fallback = bracket_suggestion(util, "200px_1fr");
    if raw == "subgrid" {
        return Err(invalid_value(
            util,
            "subgrid is not supported",
            span.clone(),
            Some(bracket_fallback),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_fallback),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let tokens = split_track_tokens(&cleaned);
        if tokens.is_empty() {
            return Err(invalid_value(
                util,
                "empty grid template",
                span.clone(),
                Some(bracket_fallback),
            ));
        }
        let mut tracks = Vec::with_capacity(tokens.len());
        for token in tokens {
            match parse_grid_track(&token) {
                Ok(track) => tracks.push(track),
                Err(reason) => {
                    return Err(invalid_value(
                        util,
                        reason,
                        span.clone(),
                        Some(bracket_fallback),
                    ));
                }
            }
        }
        return Ok(GridTemplate::Tracks(intern_tracks(&tracks)));
    }
    if let Ok(count) = raw.parse::<u16>()
        && (1..=12).contains(&count)
    {
        return Ok(GridTemplate::EqualColumns(count));
    }
    Err(invalid_value(
        util,
        "expected 1-12, none, or [tracks]",
        span.clone(),
        Some(fallback),
    ))
}

fn split_track_tokens(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;
    for ch in input.chars() {
        match ch {
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth = (depth - 1).max(0);
                current.push(ch);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

fn split_top_level_comma(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (index, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            ',' if depth == 0 => {
                parts.push(&input[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&input[start..]);
    parts
}

fn parse_grid_track(part: &str) -> Result<GridTrack, &'static str> {
    let trimmed = part.trim();
    if trimmed.is_empty() {
        return Err("empty track");
    }
    if let Some(inner) = trimmed
        .strip_prefix("minmax(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts = split_top_level_comma(inner);
        if parts.len() != 2 {
            return Err("minmax expects two arguments");
        }
        let min = parse_grid_track_size(parts[0].trim())?;
        let max = parse_grid_track_size(parts[1].trim())?;
        return Ok(GridTrack::min_max(min, max));
    }
    parse_grid_track_size(trimmed).map(GridTrack::Size)
}

fn parse_grid_track_size(text: &str) -> Result<GridTrackSize, &'static str> {
    match text {
        "auto" => Ok(GridTrackSize::Auto),
        "min-content" => Ok(GridTrackSize::MinContent),
        "max-content" => Ok(GridTrackSize::MaxContent),
        _ => {
            if let Some(value) = text.strip_suffix("fr") {
                if let Some(value) = parse_number(value)
                    && value >= 0.0
                {
                    return Ok(GridTrackSize::Fr(value));
                }
                return Err("invalid fr track size");
            }
            match crate::theme_io::parse_css_length(text) {
                Ok(Length::Px(value)) => Ok(GridTrackSize::Length(Length::Px(value))),
                Ok(Length::Rem(value)) => Ok(GridTrackSize::Length(Length::Rem(value))),
                Ok(Length::Percent(value)) => Ok(GridTrackSize::Length(Length::Percent(value))),
                _ => Err("invalid track size"),
            }
        }
    }
}

fn parse_grid_span(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    example: &str,
) -> Result<u16, Diagnostic> {
    if raw == "full" {
        return Err(invalid_value(
            util,
            "full spans are not supported",
            span.clone(),
            Some(example.to_string()),
        ));
    }
    let text = if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(example.to_string()),
            ));
        };
        inner.trim()
    } else {
        raw
    };
    match text.parse::<u16>() {
        Ok(value) if value >= 1 => Ok(value),
        _ => Err(invalid_value(
            util,
            "expected a positive integer",
            span.clone(),
            Some(example.to_string()),
        )),
    }
}

fn parse_grid_line(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    example: &str,
) -> Result<i16, Diagnostic> {
    let text = if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(example.to_string()),
            ));
        };
        inner.trim()
    } else {
        raw
    };
    text.parse::<i16>().map_err(|_| {
        invalid_value(
            util,
            "invalid grid line",
            span.clone(),
            Some(example.to_string()),
        )
    })
}

fn parse_typography(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(rest) = util.strip_prefix("font-") {
        let prop = parse_font(rest, util, span, theme)?;
        return Ok(Some(vec![prop]));
    }
    if let Some(rest) = util.strip_prefix("text-") {
        let props = parse_text(rest, util, span, theme)?;
        return Ok(Some(props));
    }
    if let Some(rest) = util.strip_prefix("leading-") {
        let value = parse_leading(rest, util, span, theme)?;
        return Ok(Some(vec![Prop::ExplicitLineHeight(value)]));
    }
    if let Some(rest) = util.strip_prefix("tracking-") {
        let prop = parse_tracking(rest, util, span)?;
        return Ok(Some(vec![prop]));
    }
    if let Some(rest) = util.strip_prefix("line-clamp-") {
        let value = parse_line_clamp(rest, util, span)?;
        return Ok(Some(vec![Prop::LineClamp(value)]));
    }
    Ok(None)
}

fn font_weight_keyword(raw: &str) -> Option<u16> {
    match raw {
        "thin" => Some(100),
        "extralight" => Some(200),
        "light" => Some(300),
        "normal" => Some(400),
        "medium" => Some(500),
        "semibold" => Some(600),
        "bold" => Some(700),
        "extrabold" => Some(800),
        "black" => Some(900),
        _ => None,
    }
}

fn parse_font(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Prop, Diagnostic> {
    if let Some(weight) = font_weight_keyword(raw) {
        return Ok(Prop::FontWeight(weight));
    }
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing font family or weight",
            span.clone(),
            Some("font-sans".to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "Inter")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            return Err(invalid_value(
                util,
                "empty font value",
                span.clone(),
                Some(bracket_suggestion(util, "Inter")),
            ));
        }
        if let Some(weight) = parse_number(trimmed)
            && (1.0..=1000.0).contains(&weight)
            && weight.fract() == 0.0
        {
            return Ok(Prop::FontWeight(weight as u16));
        }
        return Ok(Prop::FontFamily(intern_str(trimmed)));
    }
    if raw.contains('[') || raw.contains(']') {
        return Err(invalid_value(
            util,
            "invalid font value",
            span.clone(),
            Some(bracket_suggestion(util, "Inter")),
        ));
    }
    if let Some(family) = theme.get_font(raw) {
        return Ok(Prop::FontFamily(intern_str(family)));
    }
    let mut candidates: Vec<&str> = theme.font.keys().map(String::as_str).collect();
    candidates.extend_from_slice(&[
        "thin",
        "extralight",
        "light",
        "normal",
        "medium",
        "semibold",
        "bold",
        "extrabold",
        "black",
    ]);
    let suggestion = closest(raw, candidates);
    Err(diagnostic(
        RUI1002_UNKNOWN_TOKEN,
        format!("unknown font token `{raw}` in `{util}`"),
        span.clone(),
        suggestion,
    ))
}

fn is_color_arbitrary(raw: &str) -> bool {
    let Some(inner) = bracket_inner(raw) else {
        return false;
    };
    let cleaned = inner.replace('_', " ");
    let trimmed = cleaned.trim();
    let lower = trimmed.to_ascii_lowercase();
    trimmed.starts_with('#')
        || lower.starts_with("rgb(")
        || lower.starts_with("rgba(")
        || lower.starts_with("hsl(")
        || lower.starts_with("hsla(")
        || lower.starts_with("oklch(")
        || matches!(lower.as_str(), "transparent" | "black" | "white")
}

fn apply_theme_opacity(color: ThemeColor, factor: f32) -> ThemeColor {
    let apply = |channel: Rgba| channel.with_alpha((channel.a * factor).clamp(0.0, 1.0));
    ThemeColor::new(apply(color.light), apply(color.dark))
}

fn parse_text(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Vec<Prop>, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing text value",
            span.clone(),
            Some("text-sm".to_string()),
        ));
    }
    if raw.starts_with('[') {
        let (base, slash_suffix) = split_top_level_slash(raw);
        let Some(inner) = bracket_inner(base) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "14px")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if is_color_arbitrary(base) {
            let rgba = Rgba::parse(trimmed).map_err(|_| {
                invalid_value(
                    util,
                    "invalid color",
                    span.clone(),
                    Some(bracket_suggestion(util, "#0b0b0f")),
                )
            })?;
            let mut color = ThemeColor::same(rgba);
            if let Some(opacity_raw) = slash_suffix {
                let factor = color_opacity_factor(opacity_raw, util, span)?;
                color = apply_theme_opacity(color, factor);
            }
            return Ok(vec![Prop::Foreground(color)]);
        }
        let length = crate::theme_io::parse_css_length(trimmed).map_err(|_| {
            invalid_value(
                util,
                "invalid text value",
                span.clone(),
                Some(bracket_suggestion(util, "14px")),
            )
        })?;
        let mut props = vec![Prop::FontSize(length)];
        if let Some(line_height_raw) = slash_suffix {
            props.push(Prop::LineHeight(parse_leading(
                line_height_raw,
                util,
                span,
                theme,
            )?));
        }
        return Ok(props);
    }
    if raw.contains('[') || raw.contains(']') {
        return Err(invalid_value(
            util,
            "invalid text value",
            span.clone(),
            Some("text-sm".to_string()),
        ));
    }
    let (base, slash_suffix) = split_top_level_slash(raw);
    if let Some(token) = theme.get_text(base) {
        let mut props = vec![Prop::FontSize(token.size)];
        if let Some(line_height) = token.line_height {
            props.push(Prop::ImpliedLineHeight(line_height));
        }
        if let Some(line_height_raw) = slash_suffix {
            props.push(Prop::LineHeight(parse_leading(
                line_height_raw,
                util,
                span,
                theme,
            )?));
        }
        return Ok(props);
    }
    if let Some(color) = theme.get_color(base) {
        let mut color = color;
        if let Some(opacity_raw) = slash_suffix {
            let factor = color_opacity_factor(opacity_raw, util, span)?;
            color = apply_theme_opacity(color, factor);
        }
        return Ok(vec![Prop::Foreground(color)]);
    }
    let mut candidates: Vec<&str> = theme.text.keys().map(String::as_str).collect();
    candidates.extend(theme.color.keys().map(String::as_str));
    let suggestion = closest(base, candidates);
    Err(diagnostic(
        RUI1002_UNKNOWN_TOKEN,
        format!("unknown text token `{base}` in `{util}`"),
        span.clone(),
        suggestion,
    ))
}

fn invalid_leading(util: &str, span: &Range<usize>) -> Diagnostic {
    if util.starts_with("leading-") {
        invalid_keyword(
            util,
            &[
                "leading-none",
                "leading-tight",
                "leading-snug",
                "leading-normal",
                "leading-relaxed",
                "leading-loose",
            ],
            span,
        )
    } else {
        invalid_value(util, "invalid line height", span.clone(), None)
    }
}

fn parse_leading(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<LineHeight, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_leading(util, span));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "1.5")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        return crate::theme_io::parse_css_line_height(cleaned.trim()).map_err(|_| {
            invalid_value(
                util,
                "invalid line height",
                span.clone(),
                Some(bracket_suggestion(util, "1.5")),
            )
        });
    }
    match raw {
        "none" => return Ok(LineHeight::Multiplier(1.0)),
        "tight" => return Ok(LineHeight::Multiplier(1.25)),
        "snug" => return Ok(LineHeight::Multiplier(1.375)),
        "normal" => return Ok(LineHeight::Multiplier(1.5)),
        "relaxed" => return Ok(LineHeight::Multiplier(1.625)),
        "loose" => return Ok(LineHeight::Multiplier(2.0)),
        _ => {}
    }
    if let Some(multiplier) = parse_number(raw) {
        if multiplier < 0.0 {
            return Err(invalid_leading(util, span));
        }
        let value = match spacing_length(multiplier, theme) {
            Length::Px(value) => LineHeight::Px(value),
            Length::Rem(value) => LineHeight::Rem(value),
            Length::Percent(value) => LineHeight::Px(value),
            Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => {
                LineHeight::Px(multiplier * 4.0)
            }
        };
        return Ok(value);
    }
    Err(invalid_leading(util, span))
}

fn parse_tracking(raw: &str, util: &str, span: &Range<usize>) -> Result<Prop, Diagnostic> {
    let em = match raw {
        "tighter" => Some(-0.05),
        "tight" => Some(-0.025),
        "normal" => Some(0.0),
        "wide" => Some(0.025),
        "wider" => Some(0.05),
        "widest" => Some(0.1),
        _ => None,
    };
    if let Some(em) = em {
        return Ok(Prop::LetterSpacingEm(em));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "0.05em")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if let Some(value) = trimmed.strip_suffix("em").and_then(parse_number) {
            return Ok(Prop::LetterSpacingEm(value));
        }
        if let Some(value) = trimmed.strip_suffix("px").and_then(parse_number) {
            return Ok(Prop::LetterSpacing(value));
        }
        if let Some(value) = parse_number(trimmed) {
            return Ok(Prop::LetterSpacing(value));
        }
        return Err(invalid_value(
            util,
            "invalid letter spacing",
            span.clone(),
            Some(bracket_suggestion(util, "0.05em")),
        ));
    }
    if let Some(value) = parse_number(raw) {
        return Ok(Prop::LetterSpacing(value));
    }
    Err(invalid_keyword(
        util,
        &[
            "tracking-tighter",
            "tracking-tight",
            "tracking-normal",
            "tracking-wide",
            "tracking-wider",
            "tracking-widest",
        ],
        span,
    ))
}

fn parse_line_clamp(raw: &str, util: &str, span: &Range<usize>) -> Result<u32, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing line clamp",
            span.clone(),
            Some("line-clamp-2".to_string()),
        ));
    }
    let text = if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some("line-clamp-2".to_string()),
            ));
        };
        inner.trim()
    } else {
        raw
    };
    match text.parse::<u32>() {
        Ok(value) if value >= 1 => Ok(value),
        _ => Err(invalid_value(
            util,
            "expected a positive integer",
            span.clone(),
            Some("line-clamp-2".to_string()),
        )),
    }
}

fn parse_background(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(rest) = util.strip_prefix("bg-linear-to-") {
        let direction = parse_gradient_direction(rest, util, span, "bg-linear-to-")?;
        return Ok(Some(vec![Prop::GradientDirection(direction)]));
    }
    if let Some(rest) = util.strip_prefix("bg-gradient-to-") {
        let direction = parse_gradient_direction(rest, util, span, "bg-gradient-to-")?;
        return Ok(Some(vec![Prop::GradientDirection(direction)]));
    }
    if let Some(rest) = util.strip_prefix("bg-") {
        let color = parse_color_token(rest, theme, util, span, "color")?;
        return Ok(Some(vec![Prop::BackgroundColor(color)]));
    }
    if let Some(rest) = util.strip_prefix("from-") {
        let props = parse_gradient_stop("from", rest, util, span, theme)?;
        return Ok(Some(props));
    }
    if let Some(rest) = util.strip_prefix("via-") {
        let props = parse_gradient_stop("via", rest, util, span, theme)?;
        return Ok(Some(props));
    }
    if let Some(rest) = util.strip_prefix("to-") {
        let props = parse_gradient_stop("to", rest, util, span, theme)?;
        return Ok(Some(props));
    }
    Ok(None)
}

fn parse_gradient_direction(
    rest: &str,
    util: &str,
    span: &Range<usize>,
    prefix: &str,
) -> Result<GradientDirection, Diagnostic> {
    parse_choice(
        util,
        rest,
        prefix,
        &[
            ("t", GradientDirection::ToTop),
            ("tr", GradientDirection::ToTopRight),
            ("r", GradientDirection::ToRight),
            ("br", GradientDirection::ToBottomRight),
            ("b", GradientDirection::ToBottom),
            ("bl", GradientDirection::ToBottomLeft),
            ("l", GradientDirection::ToLeft),
            ("tl", GradientDirection::ToTopLeft),
        ],
        span,
    )
}

fn gradient_position_prop(kind: &str, value: f32) -> Prop {
    match kind {
        "from" => Prop::GradientFromPosition(value),
        "via" => Prop::GradientViaPosition(value),
        _ => Prop::GradientToPosition(value),
    }
}

fn gradient_color_prop(kind: &str, color: ThemeColor) -> Prop {
    match kind {
        "from" => Prop::GradientFrom(color),
        "via" => Prop::GradientVia(color),
        _ => Prop::GradientTo(color),
    }
}

fn parse_gradient_stop(
    kind: &str,
    raw: &str,
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Vec<Prop>, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing gradient stop",
            span.clone(),
            Some(format!("{kind}-primary")),
        ));
    }
    if let Some(percent) = raw.strip_suffix('%') {
        if let Some(value) = parse_number(percent)
            && (0.0..=100.0).contains(&value)
        {
            return Ok(vec![gradient_position_prop(kind, value)]);
        }
        return Err(invalid_value(
            util,
            "gradient stop position must be between 0% and 100%",
            span.clone(),
            Some(format!("{kind}-50%")),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "10%")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if let Some(percent) = trimmed.strip_suffix('%') {
            if let Some(value) = parse_number(percent)
                && (0.0..=100.0).contains(&value)
            {
                return Ok(vec![gradient_position_prop(kind, value)]);
            }
            return Err(invalid_value(
                util,
                "gradient stop position must be between 0% and 100%",
                span.clone(),
                Some(bracket_suggestion(util, "10%")),
            ));
        }
    }
    let color = parse_color_token(raw, theme, util, span, "color")?;
    Ok(vec![gradient_color_prop(kind, color)])
}

fn parse_border_family(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(props) = parse_border(util, span, theme)? {
        return Ok(Some(props));
    }
    if let Some(props) = parse_rounded(util, span, theme)? {
        return Ok(Some(props));
    }
    if let Some(props) = parse_ring(util, span, theme)? {
        return Ok(Some(props));
    }
    if let Some(props) = parse_outline(util, span, theme)? {
        return Ok(Some(props));
    }
    Ok(None)
}

fn border_side(rest: &str) -> Option<(&'static str, &str)> {
    const SIDES: [&str; 6] = ["t", "r", "b", "l", "x", "y"];
    for side in SIDES {
        if rest == side {
            return Some((side, ""));
        }
        if let Some(after) = rest
            .strip_prefix(side)
            .and_then(|value| value.strip_prefix('-'))
        {
            return Some((side, after));
        }
    }
    None
}

fn looks_like_color(raw: &str, theme: &Theme) -> bool {
    is_color_arbitrary(raw)
        || theme.get_color(raw).is_some()
        || matches!(raw, "transparent" | "current" | "inherit")
}

fn parse_border_width(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    side: Option<&str>,
) -> Result<Length, Diagnostic> {
    let plain = match side {
        Some(side) => format!("border-{side}-2"),
        None => "border-2".to_string(),
    };
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing border width",
            span.clone(),
            Some(plain),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(plain),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if trimmed == "0" {
            return Ok(Length::px(0.0));
        }
        return match crate::theme_io::parse_css_length(trimmed) {
            Ok(Length::Px(value)) if value >= 0.0 => Ok(Length::Px(value)),
            Ok(Length::Rem(value)) if value >= 0.0 => Ok(Length::Rem(value)),
            _ => Err(invalid_value(
                util,
                "invalid border width",
                span.clone(),
                Some(bracket_suggestion(util, "2px")),
            )),
        };
    }
    if let Some(value) = parse_number(raw)
        && (0.0..=1000.0).contains(&value)
        && value.fract() == 0.0
    {
        return Ok(Length::px(value));
    }
    Err(invalid_value(
        util,
        "invalid border width",
        span.clone(),
        Some(plain),
    ))
}

fn parse_border(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    let Some(rest) = util.strip_prefix("border-") else {
        return Ok(None);
    };
    if let Some((side, width_raw)) = border_side(rest) {
        if !width_raw.is_empty() && looks_like_color(width_raw, theme) {
            // `current` and `inherit` are not supported as colors, so
            // `border-current`/`border-inherit` would not parse either.
            let suggestion = if matches!(width_raw, "current" | "inherit") {
                None
            } else {
                Some(format!("border-{width_raw}"))
            };
            return Err(invalid_value(
                util,
                "per-side border colors are not supported",
                span.clone(),
                suggestion,
            ));
        }
        let width = if width_raw.is_empty() {
            Length::px(1.0)
        } else {
            parse_border_width(width_raw, util, span, Some(side))?
        };
        let props = match side {
            "t" => vec![Prop::BorderTopWidth(width)],
            "r" => vec![Prop::BorderRightWidth(width)],
            "b" => vec![Prop::BorderBottomWidth(width)],
            "l" => vec![Prop::BorderLeftWidth(width)],
            "x" => vec![Prop::BorderLeftWidth(width), Prop::BorderRightWidth(width)],
            _ => vec![Prop::BorderTopWidth(width), Prop::BorderBottomWidth(width)],
        };
        return Ok(Some(props));
    }
    if matches!(rest, "solid" | "dashed" | "dotted" | "double" | "hidden") {
        return Err(invalid_value(
            util,
            "border styles are not represented in ComputedStyle",
            span.clone(),
            None,
        ));
    }
    if rest.starts_with('[') && is_color_arbitrary(rest) {
        let color = parse_color_token(rest, theme, util, span, "color")?;
        return Ok(Some(vec![Prop::BorderColor(color)]));
    }
    if rest.starts_with('[') || rest.starts_with(|c: char| c.is_ascii_digit()) {
        let width = parse_border_width(rest, util, span, None)?;
        return Ok(Some(vec![
            Prop::BorderTopWidth(width),
            Prop::BorderRightWidth(width),
            Prop::BorderBottomWidth(width),
            Prop::BorderLeftWidth(width),
        ]));
    }
    let color = parse_color_token(rest, theme, util, span, "color")?;
    Ok(Some(vec![Prop::BorderColor(color)]))
}

#[derive(Clone, Copy)]
enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

const ALL_CORNERS: &[Corner] = &[
    Corner::TopLeft,
    Corner::TopRight,
    Corner::BottomRight,
    Corner::BottomLeft,
];
const TOP_CORNERS: &[Corner] = &[Corner::TopLeft, Corner::TopRight];
const RIGHT_CORNERS: &[Corner] = &[Corner::TopRight, Corner::BottomRight];
const BOTTOM_CORNERS: &[Corner] = &[Corner::BottomRight, Corner::BottomLeft];
const LEFT_CORNERS: &[Corner] = &[Corner::TopLeft, Corner::BottomLeft];
const START_CORNERS: &[Corner] = &[Corner::TopLeft, Corner::BottomLeft];
const END_CORNERS: &[Corner] = &[Corner::TopRight, Corner::BottomRight];
const TOP_LEFT: &[Corner] = &[Corner::TopLeft];
const TOP_RIGHT: &[Corner] = &[Corner::TopRight];
const BOTTOM_RIGHT: &[Corner] = &[Corner::BottomRight];
const BOTTOM_LEFT: &[Corner] = &[Corner::BottomLeft];

fn rounded_target(side: &str) -> Option<&'static [Corner]> {
    match side {
        "t" => Some(TOP_CORNERS),
        "r" => Some(RIGHT_CORNERS),
        "b" => Some(BOTTOM_CORNERS),
        "l" => Some(LEFT_CORNERS),
        "s" => Some(START_CORNERS),
        "e" => Some(END_CORNERS),
        "tl" => Some(TOP_LEFT),
        "tr" => Some(TOP_RIGHT),
        "br" => Some(BOTTOM_RIGHT),
        "bl" => Some(BOTTOM_LEFT),
        _ => None,
    }
}

fn parse_radius_value(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Length, Diagnostic> {
    if raw.is_empty() {
        return Ok(Length::Px(4.0));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "6px")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if trimmed == "0" {
            return Ok(Length::Px(0.0));
        }
        return crate::theme_io::parse_css_length(trimmed).map_err(|_| {
            invalid_value(
                util,
                "invalid radius",
                span.clone(),
                Some(bracket_suggestion(util, "6px")),
            )
        });
    }
    if let Some(length) = theme.get_radius(raw) {
        return Ok(length);
    }
    let candidates: Vec<&str> = theme.radius.keys().map(String::as_str).collect();
    Err(diagnostic(
        RUI1002_UNKNOWN_TOKEN,
        format!("unknown radius token `{raw}` in `{util}`"),
        span.clone(),
        closest(raw, candidates),
    ))
}

fn parse_rounded(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    let Some(rest) = util.strip_prefix("rounded-") else {
        return Ok(None);
    };
    let mut corners = ALL_CORNERS;
    let mut value_raw = rest;
    for side in ["tl", "tr", "br", "bl", "t", "r", "b", "l", "s", "e"] {
        if rest == side {
            if let Some(target) = rounded_target(side) {
                corners = target;
                value_raw = "";
            }
            break;
        }
        if let Some(after) = rest
            .strip_prefix(side)
            .and_then(|value| value.strip_prefix('-'))
        {
            if let Some(target) = rounded_target(side) {
                corners = target;
                value_raw = after;
            }
            break;
        }
    }
    let length = parse_radius_value(value_raw, util, span, theme)?;
    let mut props = Vec::with_capacity(corners.len());
    for &corner in corners {
        props.push(match corner {
            Corner::TopLeft => Prop::BorderTopLeftRadius(length),
            Corner::TopRight => Prop::BorderTopRightRadius(length),
            Corner::BottomRight => Prop::BorderBottomRightRadius(length),
            Corner::BottomLeft => Prop::BorderBottomLeftRadius(length),
        });
    }
    Ok(Some(props))
}

fn parse_px_utility(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    plain_suggestion: &str,
    bracket_replacement: &str,
) -> Result<Length, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing length",
            span.clone(),
            Some(plain_suggestion.to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(plain_suggestion.to_string()),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if trimmed == "0" {
            return Ok(Length::px(0.0));
        }
        return match crate::theme_io::parse_css_length(trimmed) {
            Ok(Length::Px(value)) if value >= 0.0 => Ok(Length::Px(value)),
            Ok(Length::Rem(value)) if value >= 0.0 => Ok(Length::Rem(value)),
            _ => Err(invalid_value(
                util,
                "invalid length",
                span.clone(),
                Some(bracket_suggestion(util, bracket_replacement)),
            )),
        };
    }
    if let Some(value) = parse_number(raw)
        && value >= 0.0
    {
        return Ok(Length::px(value));
    }
    Err(invalid_value(
        util,
        "invalid length",
        span.clone(),
        Some(plain_suggestion.to_string()),
    ))
}

fn parse_ring(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    let Some(rest) = util.strip_prefix("ring-") else {
        return Ok(None);
    };
    if let Some(offset_raw) = rest.strip_prefix("offset-") {
        if looks_like_color(offset_raw, theme) {
            return Err(invalid_value(
                util,
                "ring-offset colors are not supported",
                span.clone(),
                Some("ring-offset-2".to_string()),
            ));
        }
        let value = parse_px_utility(offset_raw, util, span, "ring-offset-2", "2px")?;
        return Ok(Some(vec![Prop::RingOffset(value)]));
    }
    if rest == "inset" {
        return Err(invalid_value(
            util,
            "ring-inset is not represented in ComputedStyle",
            span.clone(),
            None,
        ));
    }
    if rest.starts_with('[') && is_color_arbitrary(rest) {
        let color = parse_color_token(rest, theme, util, span, "color")?;
        return Ok(Some(vec![Prop::RingColor(color)]));
    }
    if rest.starts_with('[') || rest.starts_with(|c: char| c.is_ascii_digit()) {
        let width = parse_px_utility(rest, util, span, "ring-2", "2px")?;
        return Ok(Some(vec![Prop::RingWidth(width)]));
    }
    let color = parse_color_token(rest, theme, util, span, "color")?;
    Ok(Some(vec![Prop::RingColor(color)]))
}

fn parse_outline(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    let Some(rest) = util.strip_prefix("outline-") else {
        return Ok(None);
    };
    if let Some(offset_raw) = rest.strip_prefix("offset-") {
        let value = parse_px_utility(offset_raw, util, span, "outline-offset-2", "2px")?;
        return Ok(Some(vec![Prop::OutlineOffset(value)]));
    }
    if matches!(rest, "solid" | "dashed" | "dotted" | "double") {
        return Err(invalid_value(
            util,
            "outline styles are not represented in ComputedStyle",
            span.clone(),
            None,
        ));
    }
    if rest == "none" || rest == "hidden" {
        return Ok(Some(vec![Prop::OutlineWidth(Length::px(0.0))]));
    }
    if rest.starts_with('[') && is_color_arbitrary(rest) {
        let color = parse_color_token(rest, theme, util, span, "color")?;
        return Ok(Some(vec![Prop::OutlineColor(color)]));
    }
    if rest.starts_with('[') || rest.starts_with(|c: char| c.is_ascii_digit()) {
        let width = parse_px_utility(rest, util, span, "outline-2", "2px")?;
        return Ok(Some(vec![Prop::OutlineWidth(width)]));
    }
    let color = parse_color_token(rest, theme, util, span, "color")?;
    Ok(Some(vec![Prop::OutlineColor(color)]))
}

fn parse_effects(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if util == "shadow" {
        let shadows = theme.get_shadow("sm").unwrap_or(&[]);
        return Ok(Some(vec![Prop::Shadow(shadows)]));
    }
    if let Some(rest) = util.strip_prefix("shadow-") {
        if rest.is_empty() {
            return Err(invalid_value(
                util,
                "missing shadow",
                span.clone(),
                Some("shadow-md".to_string()),
            ));
        }
        if rest.starts_with('[') {
            let Some(inner) = bracket_inner(rest) else {
                return Err(invalid_value(
                    util,
                    "unclosed bracket",
                    span.clone(),
                    Some(bracket_suggestion(util, "0_1px_2px_black")),
                ));
            };
            let cleaned = inner.replace('_', " ");
            return match crate::theme_io::parse_shadow_list(&cleaned) {
                Ok(shadows) => Ok(Some(vec![Prop::Shadow(intern_shadows(&shadows))])),
                Err(_) => Err(invalid_value(
                    util,
                    "invalid shadow",
                    span.clone(),
                    Some(bracket_suggestion(util, "0_1px_2px_black")),
                )),
            };
        }
        if let Some(shadows) = theme.get_shadow(rest) {
            return Ok(Some(vec![Prop::Shadow(shadows)]));
        }
        let candidates: Vec<&str> = theme.shadow.keys().map(String::as_str).collect();
        return Err(diagnostic(
            RUI1002_UNKNOWN_TOKEN,
            format!("unknown shadow token `{rest}` in `{util}`"),
            span.clone(),
            closest(rest, candidates),
        ));
    }
    if let Some(rest) = util.strip_prefix("backdrop-blur-") {
        let value = parse_blur_value(rest, util, span, "backdrop-blur-")?;
        return Ok(Some(vec![Prop::BackdropBlur(value)]));
    }
    if let Some(rest) = util.strip_prefix("blur-") {
        let value = parse_blur_value(rest, util, span, "blur-")?;
        return Ok(Some(vec![Prop::Blur(value)]));
    }
    if let Some(rest) = util.strip_prefix("opacity-") {
        let value = parse_opacity_utility(rest, util, span)?;
        return Ok(Some(vec![Prop::Opacity(value)]));
    }
    Ok(None)
}

fn parse_blur_value(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    prefix: &str,
) -> Result<Length, Diagnostic> {
    const BLUR_TOKENS: &[(&str, f32)] = &[
        ("none", 0.0),
        ("xs", 4.0),
        ("sm", 8.0),
        ("md", 12.0),
        ("lg", 16.0),
        ("xl", 24.0),
        ("2xl", 40.0),
        ("3xl", 64.0),
    ];
    if raw.is_empty() {
        let valid: Vec<String> = BLUR_TOKENS
            .iter()
            .map(|(key, _)| format!("{prefix}{key}"))
            .collect();
        let suggestion = closest(util, valid.iter().map(String::as_str));
        return Err(invalid_value(
            util,
            "missing blur radius",
            span.clone(),
            suggestion,
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "2px")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if trimmed == "0" {
            return Ok(Length::px(0.0));
        }
        return match crate::theme_io::parse_css_length(trimmed) {
            Ok(Length::Px(value)) if value >= 0.0 => Ok(Length::Px(value)),
            Ok(Length::Rem(value)) if value >= 0.0 => Ok(Length::Rem(value)),
            _ => Err(invalid_value(
                util,
                "invalid blur radius",
                span.clone(),
                Some(bracket_suggestion(util, "2px")),
            )),
        };
    }
    if let Some((_, value)) = BLUR_TOKENS.iter().find(|(key, _)| *key == raw) {
        return Ok(Length::px(*value));
    }
    let valid: Vec<String> = BLUR_TOKENS
        .iter()
        .map(|(key, _)| format!("{prefix}{key}"))
        .collect();
    let suggestion = closest(util, valid.iter().map(String::as_str));
    Err(invalid_value(
        util,
        "invalid blur radius",
        span.clone(),
        suggestion,
    ))
}

fn parse_opacity_utility(raw: &str, util: &str, span: &Range<usize>) -> Result<f32, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing opacity",
            span.clone(),
            Some("opacity-50".to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "0.5")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        let factor = if let Some(percent) = trimmed.strip_suffix('%') {
            parse_number(percent).map(|value| value / 100.0)
        } else {
            parse_number(trimmed)
        };
        return match factor {
            Some(value) if (0.0..=1.0).contains(&value) => Ok(value),
            _ => Err(invalid_value(
                util,
                "opacity must be between 0 and 1 or a percentage",
                span.clone(),
                Some(bracket_suggestion(util, "0.5")),
            )),
        };
    }
    match parse_number(raw) {
        Some(value) if (0.0..=100.0).contains(&value) => Ok(value / 100.0),
        Some(value) if value > 100.0 => Err(invalid_value(
            util,
            "opacity must be between 0 and 100",
            span.clone(),
            Some("opacity-100".to_string()),
        )),
        _ => Err(invalid_value(
            util,
            "opacity must be between 0 and 100",
            span.clone(),
            Some("opacity-50".to_string()),
        )),
    }
}

fn parse_transforms(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(rest) = util.strip_prefix("translate-x-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::translate())?;
        return Ok(Some(vec![Prop::TranslateX(value)]));
    }
    if let Some(rest) = util.strip_prefix("translate-y-") {
        let value = parse_spacing_value(rest, theme, span, util, SpacingOpts::translate())?;
        return Ok(Some(vec![Prop::TranslateY(value)]));
    }
    if let Some(rest) = util.strip_prefix("scale-x-") {
        let value = parse_scale(rest, util, span)?;
        return Ok(Some(vec![Prop::ScaleX(value)]));
    }
    if let Some(rest) = util.strip_prefix("scale-y-") {
        let value = parse_scale(rest, util, span)?;
        return Ok(Some(vec![Prop::ScaleY(value)]));
    }
    if let Some(rest) = util.strip_prefix("scale-") {
        let value = parse_scale(rest, util, span)?;
        return Ok(Some(vec![Prop::ScaleX(value), Prop::ScaleY(value)]));
    }
    if let Some(rest) = util.strip_prefix("rotate-") {
        let value = parse_rotate(rest, util, span)?;
        return Ok(Some(vec![Prop::Rotate(value)]));
    }
    Ok(None)
}

fn parse_scale(raw: &str, util: &str, span: &Range<usize>) -> Result<f32, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing scale",
            span.clone(),
            Some("scale-100".to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "1.5")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        let factor = if let Some(percent) = trimmed.strip_suffix('%') {
            parse_number(percent).map(|value| value / 100.0)
        } else {
            parse_number(trimmed)
        };
        return factor.ok_or_else(|| {
            invalid_value(
                util,
                "invalid scale",
                span.clone(),
                Some(bracket_suggestion(util, "1.5")),
            )
        });
    }
    match parse_number(raw) {
        Some(value) => Ok(value / 100.0),
        None => Err(invalid_value(
            util,
            "invalid scale",
            span.clone(),
            Some("scale-100".to_string()),
        )),
    }
}

fn parse_rotate(raw: &str, util: &str, span: &Range<usize>) -> Result<f32, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing rotation",
            span.clone(),
            Some("rotate-45".to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "45deg")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        if let Some(degrees) = trimmed.strip_suffix("deg").and_then(parse_number) {
            return Ok(degrees);
        }
        if let Some(degrees) = parse_number(trimmed) {
            return Ok(degrees);
        }
        return Err(invalid_value(
            util,
            "invalid rotation",
            span.clone(),
            Some(bracket_suggestion(util, "45deg")),
        ));
    }
    parse_number(raw).ok_or_else(|| {
        invalid_value(
            util,
            "invalid rotation",
            span.clone(),
            Some("rotate-45".to_string()),
        )
    })
}

/// Descriptor of `animate-in` and `animate-out`; `duration-*` and `ease-*`
/// override its timing in `resolve`.
fn motion_animation(name: &'static str) -> Animation {
    Animation::new(name, 150.0, Easing::Ease)
}

/// Parses the values of `animate-in` and `animate-out`: `fade-in-0`,
/// `zoom-out-95`, `slide-in-from-top-2`, `slide-out-to-left`.
fn parse_animation_motion(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    for (prefix, scale, enter) in [
        ("fade-in", false, true),
        ("fade-out", false, false),
        ("zoom-in", true, true),
        ("zoom-out", true, false),
    ] {
        let Some(rest) = util.strip_prefix(prefix) else {
            continue;
        };
        let value = match rest.strip_prefix('-') {
            Some(raw) if scale => parse_scale(raw, util, span)?,
            Some(raw) => parse_opacity_utility(raw, util, span)?,
            None if rest.is_empty() => 0.0,
            None => continue,
        };
        let motion = if scale {
            AnimationMotion::Scale(value)
        } else {
            AnimationMotion::Opacity(value)
        };
        return Ok(Some(vec![motion_prop(enter, motion)]));
    }
    for (prefix, enter) in [("slide-in-from-", true), ("slide-out-to-", false)] {
        let Some(rest) = util.strip_prefix(prefix) else {
            continue;
        };
        for (side, horizontal, sign) in [
            ("top", false, -1.0),
            ("bottom", false, 1.0),
            ("left", true, -1.0),
            ("right", true, 1.0),
        ] {
            let Some(raw) = rest.strip_prefix(side) else {
                continue;
            };
            let distance = match raw.strip_prefix('-') {
                Some(raw) => parse_spacing_value(raw, theme, span, util, SpacingOpts::translate())?,
                None if raw.is_empty() => Length::Percent(100.0),
                None => continue,
            };
            let offset = match distance {
                Length::Px(value) => Length::Px(value * sign),
                Length::Rem(value) => Length::Rem(value * sign),
                Length::Percent(value) => Length::Percent(value * sign),
                other => other,
            };
            let motion = if horizontal {
                AnimationMotion::TranslateX(offset)
            } else {
                AnimationMotion::TranslateY(offset)
            };
            return Ok(Some(vec![motion_prop(enter, motion)]));
        }
    }
    Ok(None)
}

fn motion_prop(enter: bool, motion: AnimationMotion) -> Prop {
    if enter {
        Prop::EnterMotion(motion)
    } else {
        Prop::ExitMotion(motion)
    }
}

fn parse_transition(
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(rest) = util.strip_prefix("transition-") {
        let properties = parse_transition_properties(rest, util, span)?;
        return Ok(Some(vec![Prop::TransitionProperties(properties)]));
    }
    if let Some(rest) = util.strip_prefix("duration-") {
        let ms = parse_time_ms(rest, util, span, "duration-150", "200ms")?;
        return Ok(Some(vec![Prop::TransitionDuration(ms)]));
    }
    if let Some(rest) = util.strip_prefix("delay-") {
        let ms = parse_time_ms(rest, util, span, "delay-150", "200ms")?;
        return Ok(Some(vec![Prop::TransitionDelay(ms)]));
    }
    if let Some(rest) = util.strip_prefix("ease-") {
        let easing = parse_easing_value(rest, util, span, theme)?;
        return Ok(Some(vec![Prop::TransitionEasing(easing)]));
    }
    if let Some(rest) = util.strip_prefix("animate-") {
        match rest {
            "none" => return Ok(Some(vec![Prop::ClearAnimation])),
            "in" => return Ok(Some(vec![Prop::Animation(motion_animation("enter"))])),
            "out" => return Ok(Some(vec![Prop::Animation(motion_animation("exit"))])),
            _ => {}
        }
        if let Some(animation) = theme.get_animate(rest) {
            if let Some(keyframes) = theme.get_keyframes(animation.name) {
                return Ok(Some(vec![Prop::AnimationWithKeyframes(
                    animation, *keyframes,
                )]));
            }
            return Ok(Some(vec![Prop::Animation(animation)]));
        }
        let candidates: Vec<&str> = theme.animate.keys().map(String::as_str).collect();
        return Err(diagnostic(
            RUI1002_UNKNOWN_TOKEN,
            format!("unknown animation token `{rest}` in `{util}`"),
            span.clone(),
            closest(rest, candidates),
        ));
    }
    Ok(None)
}

fn parse_transition_properties(
    raw: &str,
    util: &str,
    span: &Range<usize>,
) -> Result<TransitionProperties, Diagnostic> {
    let suggestion = "transition-[color,box-shadow]".to_string();
    let Some(inner) = bracket_inner(raw) else {
        return Err(invalid_value(
            util,
            "unsupported transition property list (expected [property,...])",
            span.clone(),
            Some(suggestion),
        ));
    };
    let cleaned = inner.replace('_', " ");
    let mut properties = TransitionProperties::NONE;
    let mut any = false;
    for part in split_top_level_comma(&cleaned) {
        let name = part.trim().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        let flag = match name.as_str() {
            "all" => ALL_TRANSITIONS,
            "color" | "background-color" | "border-color" => TransitionProperties::COLOR,
            "opacity" => TransitionProperties::OPACITY,
            "box-shadow" => TransitionProperties::SHADOW,
            "layout" => TransitionProperties::LAYOUT,
            "transform" | "translate" | "scale" | "rotate" => TransitionProperties::TRANSFORM,
            _ => {
                return Err(invalid_value(
                    util,
                    &format!("unsupported transition property `{name}`"),
                    span.clone(),
                    Some(suggestion),
                ));
            }
        };
        properties = properties.union(flag);
        any = true;
    }
    if !any {
        return Err(invalid_value(
            util,
            "empty transition property list",
            span.clone(),
            Some(suggestion),
        ));
    }
    Ok(properties)
}

fn parse_time_ms(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    plain_suggestion: &str,
    bracket_replacement: &str,
) -> Result<f32, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing duration",
            span.clone(),
            Some(plain_suggestion.to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(plain_suggestion.to_string()),
            ));
        };
        let cleaned = inner.replace('_', " ");
        let trimmed = cleaned.trim();
        let value = if let Some(ms) = trimmed.strip_suffix("ms") {
            parse_number(ms)
        } else if let Some(seconds) = trimmed.strip_suffix('s') {
            parse_number(seconds).map(|value| value * 1000.0)
        } else {
            parse_number(trimmed)
        };
        return match value {
            Some(value) if value >= 0.0 => Ok(value),
            _ => Err(invalid_value(
                util,
                "invalid time value",
                span.clone(),
                Some(bracket_suggestion(util, bracket_replacement)),
            )),
        };
    }
    match parse_number(raw) {
        Some(value) if value >= 0.0 => Ok(value),
        _ => Err(invalid_value(
            util,
            "invalid time value",
            span.clone(),
            Some(plain_suggestion.to_string()),
        )),
    }
}

fn parse_easing_value(
    raw: &str,
    util: &str,
    span: &Range<usize>,
    theme: &Theme,
) -> Result<Easing, Diagnostic> {
    if raw.is_empty() {
        return Err(invalid_value(
            util,
            "missing easing",
            span.clone(),
            Some("ease-out".to_string()),
        ));
    }
    if raw.starts_with('[') {
        let Some(inner) = bracket_inner(raw) else {
            return Err(invalid_value(
                util,
                "unclosed bracket",
                span.clone(),
                Some(bracket_suggestion(util, "cubic-bezier(0.4,0,0.2,1)")),
            ));
        };
        let cleaned = inner.replace('_', " ");
        return crate::theme_io::parse_ease(cleaned.trim()).map_err(|_| {
            invalid_value(
                util,
                "invalid easing",
                span.clone(),
                Some(bracket_suggestion(util, "cubic-bezier(0.4,0,0.2,1)")),
            )
        });
    }
    if let Some(easing) = theme.get_ease(raw) {
        return Ok(easing);
    }
    let mut candidates: Vec<&str> = theme.ease.keys().map(String::as_str).collect();
    candidates.extend_from_slice(&["linear", "ease", "in", "out", "in-out"]);
    Err(diagnostic(
        RUI1002_UNKNOWN_TOKEN,
        format!("unknown ease token `{raw}` in `{util}`"),
        span.clone(),
        closest(raw, candidates),
    ))
}

fn parse_interaction(util: &str, span: &Range<usize>) -> Result<Option<Vec<Prop>>, Diagnostic> {
    if let Some(rest) = util.strip_prefix("cursor-") {
        let style = parse_choice(
            util,
            rest,
            "cursor-",
            &[
                ("auto", CursorStyle::Default),
                ("default", CursorStyle::Default),
                ("pointer", CursorStyle::Pointer),
                ("text", CursorStyle::Text),
                ("crosshair", CursorStyle::Crosshair),
                ("move", CursorStyle::Move),
                ("not-allowed", CursorStyle::NotAllowed),
                ("grab", CursorStyle::Grab),
                ("grabbing", CursorStyle::Grabbing),
                ("ew-resize", CursorStyle::ResizeHorizontal),
                ("col-resize", CursorStyle::ResizeHorizontal),
                ("ns-resize", CursorStyle::ResizeVertical),
                ("row-resize", CursorStyle::ResizeVertical),
                ("nwse-resize", CursorStyle::ResizeNwSe),
                ("nesw-resize", CursorStyle::ResizeNeSw),
                ("wait", CursorStyle::Wait),
                ("progress", CursorStyle::Progress),
                ("help", CursorStyle::Help),
            ],
            span,
        )?;
        return Ok(Some(vec![Prop::Cursor(style)]));
    }
    Ok(None)
}

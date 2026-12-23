//! CPU, memory and load over the last minutes.

use rui::AnyView;
use rui::canvas::{Canvas, CanvasContext, CanvasProps};
use rui::events::{InputEvent, KeyState};
use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::tree::TreeHandle;
use rui::view::NodeRef;

use super::chart::{self, Scale};
use super::clipped;
use super::toolbar::ICON_BUTTON;
use crate::format;
use crate::history::{History, Metric, WINDOW};
use crate::state::{AppState, Summary};

pub(crate) fn overview(state: AppState, tree: TreeHandle) -> impl View {
    let history_open = state.history_open;
    let dark = tree.color_scheme();
    view! {
        <div class="flex h-48 shrink-0 border-b border-border" test_id="overview">
            <div class="flex w-2/5 min-w-0 px-4 pt-3 pb-2">
                {metric(state.clone(), dark, Metric::Cpu)}
            </div>
            <div class="flex w-3/10 min-w-0 border-l border-border px-4 pt-3 pb-2">
                {metric(state.clone(), dark, Metric::Memory)}
            </div>
            <div class="relative flex w-3/10 min-w-0 border-l border-border px-4 pt-3 pb-2">
                {metric(state.clone(), dark, Metric::Load)}
                <div class="absolute top-2 right-2 flex">
                    <Pressable
                        class={ICON_BUTTON}
                        label="Show the chart data as a table"
                        test_id="show-history"
                        on:press={move || history_open.set(true)}
                    >
                        <svg src={rui::icons::TABLE.svg()} class="size-4" />
                    </Pressable>
                </div>
            </div>
        </div>
    }
}

fn title(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "CPU",
        Metric::Memory => "Memory",
        Metric::Load => "Load",
    }
}

/// A value as the headline and the axis write it.
pub(crate) fn value_text(metric: Metric, value: f64) -> String {
    match metric {
        Metric::Cpu => format!("{value:.0}%"),
        Metric::Memory => format::bytes(value as u64),
        Metric::Load => format!("{value:.2}"),
    }
}

/// The value at the top of the y axis.
fn axis_max(metric: Metric, summary: Option<Summary>, history: &History) -> f64 {
    match metric {
        Metric::Cpu => 100.0,
        Metric::Memory => summary
            .map(|summary| summary.memory.total as f64)
            .filter(|total| *total > 0.0)
            .unwrap_or(1.0),
        Metric::Load => {
            let cores = summary.map_or(1, |summary| summary.cores.max(1));
            let peak = history.stats(Metric::Load).map_or(0.0, |stats| stats.peak);
            // Whole halves of the core count, so the grid stays readable.
            let step = f64::from(cores) / 2.0;
            ((peak.max(f64::from(cores)) / step).ceil() * step).max(1.0)
        }
    }
}

/// The text alternative of a chart.
fn summary_text(metric: Metric, history: &History) -> String {
    let name = match metric {
        Metric::Cpu => "CPU",
        Metric::Memory => "Memory in use",
        Metric::Load => "Load average",
    };
    let minutes = WINDOW.as_secs() / 60;
    match history.stats(metric) {
        None => format!("{name}: nothing measured yet."),
        Some(stats) => format!(
            "{name} over the last {minutes} minutes: now {}, average {}, peak {}. \
             Left and right arrows step through the samples.",
            value_text(metric, stats.latest),
            value_text(metric, stats.average),
            value_text(metric, stats.peak),
        ),
    }
}

/// The words beside the headline when no sample is under the pointer.
fn detail_text(metric: Metric, summary: Option<Summary>) -> String {
    let Some(summary) = summary else {
        return String::new();
    };
    match metric {
        Metric::Cpu if summary.cpu.is_none() => String::from("Measuring"),
        Metric::Cpu => format!("of {} cores", summary.cores),
        Metric::Memory => format!("of {}", format::size(summary.memory.total)),
        Metric::Load => summary.load.map_or_else(
            || String::from("Not reported here"),
            |load| format!("5 min {:.2}, 15 min {:.2}", load[1], load[2]),
        ),
    }
}

/// One headline and its chart.
fn metric(
    state: AppState,
    scheme: rui::reactive::Signal<ColorScheme>,
    metric: Metric,
) -> impl View {
    let (history, summary) = (state.history, state.summary);
    // The sample under the pointer or picked with the arrow keys.
    let hover: rui::reactive::Signal<Option<usize>> = signal(None);
    let node = NodeRef::new();

    let shown = memo(move || {
        history.with(|history| {
            let point = hover
                .get()
                .and_then(|index| history.get(index))
                .or_else(|| history.latest())?;
            let age = history.latest()?.at.saturating_sub(point.at);
            Some((point.value(metric), age.as_secs()))
        })
    });
    let headline = move || match shown.get() {
        Some((Some(value), _)) => value_text(metric, value),
        _ => String::from("–"),
    };
    let detail = move || match (hover.get(), shown.get()) {
        (Some(_), Some((_, age))) => format::ago(std::time::Duration::from_secs(age)),
        _ => detail_text(metric, summary.get()),
    };
    let label = move || history.with(|history| summary_text(metric, history));
    let max_label = move || {
        let summary = summary.get();
        let max = history.with(|history| axis_max(metric, summary, history));
        match (metric, summary) {
            (Metric::Cpu, _) => value_text(metric, max),
            (_, None) => String::new(),
            (Metric::Memory, _) => format::size(max as u64),
            (Metric::Load, _) => format!("{max:.0}"),
        }
    };
    // The line between the two ends of the time axis.
    let footnote = move || match (metric, summary.get()) {
        (Metric::Load, Some(summary)) if summary.cores > 0 => {
            format!("Dashed: {} cores", summary.cores)
        }
        (Metric::Memory, Some(summary)) if summary.memory.swap_used > 0 => {
            format!("Swap: {}", format::size(summary.memory.swap_used))
        }
        _ => String::new(),
    };

    let draw = move |ctx: &mut CanvasContext, size: Size| {
        let summary = summary.get();
        let dark = scheme.get() == ColorScheme::Dark;
        let hover = hover.get();
        history.with(|history| {
            let scale = Scale {
                size,
                max: axis_max(metric, summary, history),
            };
            let reference = (metric == Metric::Load)
                .then(|| summary.map(|summary| f64::from(summary.cores)))
                .flatten();
            chart::draw(
                ctx,
                scale,
                history,
                metric,
                chart::palette(metric, dark),
                reference,
                hover,
            );
        });
    };
    let canvas = Canvas(
        CanvasProps::builder()
            .draw(draw)
            .class(tw!("h-full w-full"))
            .build(),
    );

    let on_move = {
        let node = node.clone();
        move |cx: &mut EventCtx<'_>| {
            let (Some(position), Some(bounds)) = (cx.pointer_position(), node.bounds()) else {
                return;
            };
            let scale = Scale {
                size: bounds.size,
                max: 1.0,
            };
            let index = history
                .with_untracked(|history| scale.index_at(history, position.x - bounds.left()));
            if index != hover.get_untracked() {
                hover.set(index);
            }
        }
    };
    let leave = move |_: &mut EventCtx<'_>| {
        if hover.get_untracked().is_some() {
            hover.set(None);
        }
    };
    let on_key = move |cx: &mut EventCtx<'_>| {
        let InputEvent::Key(key) = cx.input() else {
            return;
        };
        if key.state != KeyState::Pressed {
            return;
        }
        let count = history.with_untracked(History::len);
        let Some(last) = count.checked_sub(1) else {
            return;
        };
        let current = hover.get_untracked().unwrap_or(last).min(last);
        let next = match key.key {
            Key::Named(NamedKey::ArrowLeft) => Some(current.saturating_sub(1)),
            Key::Named(NamedKey::ArrowRight) => Some((current + 1).min(last)),
            Key::Named(NamedKey::Home) => Some(0),
            Key::Named(NamedKey::End) => Some(last),
            Key::Named(NamedKey::Escape) => None,
            _ => return,
        };
        hover.set(next);
        cx.prevent_default();
        cx.stop_propagation();
    };

    let minutes_ago = format!("{} min ago", WINDOW.as_secs() / 60);
    let row = tw!("flex min-w-0 items-baseline gap-2");
    // The table button sits over the end of the load headline.
    let heading = if metric == Metric::Load {
        row.merge(tw!("pr-8"))
    } else {
        row
    };
    let test_id = format!("chart-{}", title(metric).to_lowercase());
    AnyView::new(view! {
        <div class="flex min-w-0 flex-1 flex-col gap-1">
            <div class={heading}>
                <span class="shrink-0 text-xs font-medium text-muted-foreground">{title(metric)}</span>
                <span class="shrink-0 text-2xl font-semibold" test_id={format!("{test_id}-value")}>
                    {headline}
                </span>
                <div class="flex min-w-0 text-xs text-muted-foreground">{clipped(detail)}</div>
            </div>
            <div
                class="relative flex min-h-0 flex-1 rounded-sm outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                node_ref={node}
                role="img"
                label={label}
                tabindex="0"
                test_id={test_id}
                on:move={on_move}
                on:pointer-leave={leave}
                on:blur={leave}
                on:key-down={on_key}
            >
                {canvas}
                <span class="absolute top-0 left-0 rounded-sm bg-background/80 px-0.5 font-mono text-[10px] text-muted-foreground">
                    {max_label}
                </span>
            </div>
            <div class="flex justify-between gap-2 text-[11px] text-muted-foreground">
                <span class="shrink-0">{minutes_ago}</span>
                <div class="flex min-w-0">{clipped(footnote)}</div>
                <span class="shrink-0">"now"</span>
            </div>
        </div>
    })
}

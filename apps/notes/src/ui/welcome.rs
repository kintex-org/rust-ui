//! The first screen, before a folder is open.

use rui::icons::{FOLDER_OPEN, NOTEBOOK_PEN};
use rui::prelude::*;

use super::common::{glyph, keys};
use super::items::button::{Button, ButtonProps};
use super::items::empty::{
    Empty, EmptyContent, EmptyContentProps, EmptyDescription, EmptyDescriptionProps, EmptyHeader,
    EmptyHeaderProps, EmptyMedia, EmptyMediaProps, EmptyProps, EmptyTitle, EmptyTitleProps,
    Variant,
};
use crate::state::AppState;
use crate::state::commands::Action;

pub(super) fn welcome(state: AppState) -> impl View {
    view! {
        <main class="flex h-full w-full items-center justify-center p-8" test_id="welcome">
            <Empty class={tw!("max-w-md")}>
                <EmptyHeader>
                    <EmptyMedia variant={Variant::Icon}>
                        {glyph(NOTEBOOK_PEN, tw!("size-5 text-primary"))}
                    </EmptyMedia>
                    <EmptyTitle>"Open a notes folder"</EmptyTitle>
                    <EmptyDescription>
                        "Your notes are the Markdown files in one folder. Choose it, or drop it onto this window."
                    </EmptyDescription>
                </EmptyHeader>
                <EmptyContent>
                    <Button on_press={move || state.choose_folder()}>
                        {glyph(FOLDER_OPEN, tw!("size-4"))}
                        "Open folder…"
                    </Button>
                    <div class="flex items-center gap-2 text-xs text-muted-foreground">
                        "or press" {keys(Action::OpenFolder)}
                    </div>
                </EmptyContent>
            </Empty>
        </main>
    }
}

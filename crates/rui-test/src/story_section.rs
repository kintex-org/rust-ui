//! Raw linker-section access for `#[story]` descriptors.
//!
//! The linker-section names and the `#[repr(C)]` layout are the contract
//! documented in `docs/content/5.reference/architecture.md`. This module is the only place in
//! `rui-test` that needs `unsafe`: reading the boundaries of a linker
//! section and iterating the entries between them. All returned entries are
//! copied into owned values immediately; no pointer escapes this module.
//!
//! On Linux the ELF linker provides `__start_rui_stories` and
//! `__stop_rui_stories`; on macOS ld64 provides
//! `section$start$__DATA$__rui_stories` and
//! `section$end$__DATA$__rui_stories`. On Windows the entries live in
//! `.rdata$rui_stories$m` between start and end sentinels in
//! `.rdata$rui_stories$a` and `.rdata$rui_stories$z`. Guard sentinels are
//! emitted on every platform so an empty section still exists and can be
//! scanned without dereferencing undefined symbols.

#![allow(unsafe_code)]

use rui_core::view::{AnyView, div};

/// One `#[story]` entry as emitted by the macro.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct StoryEntry {
    pub(crate) name: &'static str,
    pub(crate) id: &'static str,
    pub(crate) build: fn() -> AnyView,
}

fn sentinel_build() -> AnyView {
    AnyView::new(div())
}

const SENTINEL: StoryEntry = StoryEntry {
    name: "",
    id: "",
    build: sentinel_build,
};

#[used]
#[allow(dead_code)]
#[cfg_attr(target_os = "linux", unsafe(link_section = "rui_stories"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__rui_stories"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".rdata$rui_stories$a"))]
static START_SENTINEL: StoryEntry = SENTINEL;

#[used]
#[allow(dead_code)]
#[cfg_attr(target_os = "linux", unsafe(link_section = "rui_stories"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__rui_stories"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".rdata$rui_stories$z"))]
static END_SENTINEL: StoryEntry = SENTINEL;

#[cfg(target_os = "linux")]
unsafe extern "C" {
    #[link_name = "__start_rui_stories"]
    static SECTION_START: u8;
    #[link_name = "__stop_rui_stories"]
    static SECTION_STOP: u8;
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    #[link_name = "\u{1}section$start$__DATA$__rui_stories"]
    static SECTION_START: u8;
    #[link_name = "\u{1}section$end$__DATA$__rui_stories"]
    static SECTION_STOP: u8;
}

/// Returns every registered story entry copied out of the linker section.
///
/// Sentinel entries (empty ID) are skipped, so an empty section yields an
/// empty vector.
pub(crate) fn entries() -> Vec<StoryEntry> {
    #[cfg(target_os = "linux")]
    let (start, end) = {
        // The sentinels force the section and its boundary symbols to exist;
        // the symbols are provided by the linker and only their addresses are
        // read here.
        (
            &raw const SECTION_START as *const StoryEntry,
            &raw const SECTION_STOP as *const StoryEntry,
        )
    };
    #[cfg(target_os = "macos")]
    let (start, end) = {
        // The sentinels force the section and ld64's section boundary symbols
        // to exist; only their addresses are read here.
        (
            &raw const SECTION_START as *const StoryEntry,
            &raw const SECTION_STOP as *const StoryEntry,
        )
    };
    #[cfg(target_os = "windows")]
    let (start, end) = (&raw const START_SENTINEL, &raw const END_SENTINEL);
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let (start, end) = (
        &raw const START_SENTINEL as *const StoryEntry,
        &raw const END_SENTINEL as *const StoryEntry,
    );

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (start, end);
        Vec::new()
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        // SAFETY: both pointers are linker-section boundaries (or sentinels
        // placing the entries between them) produced under the layout contract
        // in docs/content/5.reference/architecture.md.
        match unsafe { collect_between(start, end) } {
            Ok(entries) => entries,
            Err(error) => {
                panic!("invalid #[story] linker section: {error}; rebuild after updating rust-ui")
            }
        }
    }
}

/// Error returned when the linker section does not match the entry layout.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SectionError {
    /// The section start is not aligned to `StoryEntry`.
    Misaligned {
        /// Address of the section start.
        address: usize,
        /// Required alignment in bytes.
        alignment: usize,
    },
    /// The section length is not a whole number of entries.
    NotMultiple {
        /// Section length in bytes.
        byte_len: usize,
        /// Size of one `StoryEntry` in bytes.
        entry_size: usize,
    },
}

impl std::fmt::Display for SectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Misaligned { address, alignment } => write!(
                f,
                "section start {address:#x} is not aligned to {alignment} bytes"
            ),
            Self::NotMultiple {
                byte_len,
                entry_size,
            } => write!(
                f,
                "section length {byte_len} is not a multiple of the {entry_size}-byte entry size"
            ),
        }
    }
}

/// Copies entries from the half-open range `[start, end)`, skipping sentinels.
///
/// Linkers may pad between `$`-groups (Windows) with all-zero slots. Those
/// slots never form a valid `StoryEntry` because their `&'static str` fields
/// would hold null pointers, so the raw bytes are checked before any
/// `StoryEntry` is read. A length that is not a multiple of the entry size is
/// reported as an error instead of silently yielding an empty list.
///
/// # Safety
///
/// `start` and `end` must be ordered pointers into one contiguous linker
/// section aligned to `StoryEntry`, or be sentinel addresses bracketing such
/// entries. Non-zero slots must hold initialized `StoryEntry` statics; zeroed
/// slots are skipped without reading their fields.
unsafe fn collect_between(
    start: *const StoryEntry,
    end: *const StoryEntry,
) -> Result<Vec<StoryEntry>, SectionError> {
    if start.is_null() || end.is_null() {
        return Ok(Vec::new());
    }
    let start_addr = start as usize;
    let end_addr = end as usize;
    if end_addr < start_addr {
        return Ok(Vec::new());
    }
    let entry_size = std::mem::size_of::<StoryEntry>();
    let entry_align = std::mem::align_of::<StoryEntry>();
    if entry_size == 0 || !start_addr.is_multiple_of(entry_align) {
        return Err(SectionError::Misaligned {
            address: start_addr,
            alignment: entry_align,
        });
    }
    let byte_len = end_addr - start_addr;
    if !byte_len.is_multiple_of(entry_size) {
        return Err(SectionError::NotMultiple {
            byte_len,
            entry_size,
        });
    }
    let count = byte_len / entry_size;
    let mut entries = Vec::new();
    for index in 0..count {
        // SAFETY: index is below count, so the slot lies inside the range
        // described by start/end.
        let slot = unsafe { start.add(index) };
        let mut all_zero = true;
        for offset in 0..entry_size {
            // SAFETY: reading bytes never requires alignment and stays inside
            // the current slot.
            let byte = unsafe { *slot.cast::<u8>().add(offset) };
            if byte != 0 {
                all_zero = false;
                break;
            }
        }
        if all_zero {
            continue;
        }
        // SAFETY: the slot is aligned inside the section and not all-zero, so
        // it holds one macro-emitted StoryEntry whose fields were initialized
        // as statics. It is copied by value and never borrowed past the call.
        let entry = unsafe { slot.read() };
        if !entry.id.is_empty() {
            entries.push(entry);
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &'static str, id: &'static str) -> StoryEntry {
        StoryEntry {
            name,
            id,
            build: sentinel_build,
        }
    }

    #[test]
    fn scans_entries_between_sentinels_and_skips_sentinels() {
        let entries = [
            SENTINEL,
            entry("outline", "src/ui/button.rs:4:8"),
            entry("filled", "src/ui/button.rs:8:8"),
            SENTINEL,
        ];
        // SAFETY: the slice is contiguous, aligned, and initialized.
        let found =
            unsafe { collect_between(&entries[0], &entries[3]) }.expect("valid section layout");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "outline");
        assert_eq!(found[0].id, "src/ui/button.rs:4:8");
        assert_eq!(found[1].name, "filled");
    }

    #[test]
    fn skips_zeroed_padding_slots_between_entries() {
        use std::mem::MaybeUninit;
        let mut slots: [MaybeUninit<StoryEntry>; 5] = [const { MaybeUninit::uninit() }; 5];
        slots[0].write(SENTINEL);
        slots[1].write(entry("first", "src/a.rs:1:1"));
        // SAFETY: slot 2 is owned by this array and deliberately zero-filled,
        // exactly like linker padding between Windows `$`-groups.
        unsafe {
            std::ptr::write_bytes(slots[2].as_mut_ptr(), 0, 1);
        }
        slots[3].write(entry("second", "src/b.rs:2:2"));
        slots[4].write(entry("", ""));
        let start: *const StoryEntry = slots.as_ptr().cast();
        // SAFETY: all five slots cover the range [start, start + 5); the zeroed
        // slot is skipped before any field is read.
        let found =
            unsafe { collect_between(start, start.add(5)) }.expect("zeroed padding slot is valid");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "first");
        assert_eq!(found[1].name, "second");
    }

    #[test]
    fn section_length_not_a_multiple_of_entry_size_is_an_error() {
        let entries = [SENTINEL, entry("outline", "src/ui/button.rs:4:8")];
        let entry_size = std::mem::size_of::<StoryEntry>();
        let start = entries.as_ptr();
        // SAFETY: the end pointer is only compared as an address; the length
        // check rejects it before any entry is read.
        let end = unsafe { start.cast::<u8>().add(entry_size + 3) }.cast::<StoryEntry>();
        // SAFETY: start is aligned and the rejected range is never dereferenced.
        let result = unsafe { collect_between(start, end) };
        match result {
            Err(SectionError::NotMultiple {
                byte_len,
                entry_size: size,
            }) => {
                assert_eq!(byte_len, entry_size + 3);
                assert_eq!(size, entry_size);
            }
            Err(other) => panic!("unexpected error: {other}"),
            Ok(found) => panic!("expected length error, got {} entries", found.len()),
        }
    }

    #[test]
    fn empty_section_yields_no_entries() {
        let entries = [SENTINEL, SENTINEL];
        // SAFETY: the slice is contiguous, aligned, and initialized.
        let found =
            unsafe { collect_between(&entries[0], &entries[1]) }.expect("valid section layout");
        assert!(found.is_empty());
        // SAFETY: the single slot is owned and deliberately zero-filled.
        let mut zeroed: [std::mem::MaybeUninit<StoryEntry>; 1] =
            [const { std::mem::MaybeUninit::uninit() }; 1];
        unsafe {
            std::ptr::write_bytes(zeroed.as_mut_ptr(), 0, 1);
        }
        let start: *const StoryEntry = zeroed.as_ptr().cast();
        // SAFETY: the zeroed slot is skipped without reading its fields.
        let found = unsafe { collect_between(start, start.add(1)) }.expect("zeroed slot layout");
        assert!(found.is_empty());
        assert!(
            super::entries().iter().all(|entry| !entry.id.is_empty()),
            "registered entries must never include the guard sentinels"
        );
    }

    #[test]
    fn null_or_reversed_bounds_are_ignored() {
        // SAFETY: null pointers are rejected before any dereference.
        let found = unsafe { collect_between(std::ptr::null(), std::ptr::null()) }
            .expect("null bounds yield no entries");
        assert!(found.is_empty());
        let entries = [SENTINEL, SENTINEL];
        // SAFETY: reversed bounds are rejected before any dereference.
        let found = unsafe { collect_between(&entries[1], &entries[0]) }
            .expect("reversed bounds yield no entries");
        assert!(found.is_empty());
    }
}

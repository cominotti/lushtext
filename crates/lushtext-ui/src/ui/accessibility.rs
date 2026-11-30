// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared GTK accessibility helpers for UI adapters.
//!
//! This module stays in the UI layer because it works directly with GTK's
//! `GtkAccessible` contract. It keeps product-facing names, descriptions,
//! states, row metadata, and announcements consistent without pulling GTK into
//! domain or service code.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gtk4::prelude::*;

/// Maximum text length for app-owned accessibility announcements.
///
/// Announcements are for workflow context, not content export. Capping them
/// avoids flooding screen readers and protects private document/note text from
/// accidentally becoming an unbounded accessibility event.
///
/// Kind: presentation cap; 240 rounded up to a power of two (`power-of-two-thresholds`
/// task 4.6): 128 would cut shipped announcements (the reduced-features notice
/// reaches 229 characters, pinned by a unit test), so the cap takes 256, the
/// power of two at or above the longest shipped template.
pub const DEFAULT_ANNOUNCEMENT_LIMIT: usize = 256;

/// Debounce window for result-count announcements after a user is typing.
const DEBOUNCED_RESULTS_COOLDOWN: Duration = Duration::from_millis(500);
/// Minimum spacing for progress milestones from long-running workflows.
const PROGRESS_MILESTONE_COOLDOWN: Duration = Duration::from_secs(1);
/// Minimum spacing for repeated visible status updates with the same meaning.
const STATUS_UPDATE_COOLDOWN: Duration = Duration::from_secs(2);

/// Announcement lane for user-meaningful accessibility events.
///
/// The lane decides both priority and throttling. High-priority alerts bypass
/// throttling because errors and destructive confirmations should not be
/// hidden behind a previous status update.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AnnouncementLane {
    /// Debounced search or filter result summaries.
    DebouncedResults,
    /// Bounded milestones from indexing, refresh, or replace workflows.
    ProgressMilestone,
    /// Repeated non-blocking status text that should not chatter.
    StatusUpdate,
    /// High-priority alerts such as failed saves or destructive confirmations.
    Alert,
}

impl AnnouncementLane {
    /// Return the GTK announcement priority for this lane.
    #[must_use]
    pub fn priority(self) -> gtk4::AccessibleAnnouncementPriority {
        match self {
            Self::DebouncedResults | Self::ProgressMilestone | Self::StatusUpdate => {
                gtk4::AccessibleAnnouncementPriority::Medium
            }
            Self::Alert => gtk4::AccessibleAnnouncementPriority::High,
        }
    }

    /// Return the minimum interval before the same lane/key may announce again.
    #[must_use]
    pub fn cooldown(self) -> Duration {
        match self {
            Self::DebouncedResults => DEBOUNCED_RESULTS_COOLDOWN,
            Self::ProgressMilestone => PROGRESS_MILESTONE_COOLDOWN,
            Self::StatusUpdate => STATUS_UPDATE_COOLDOWN,
            Self::Alert => Duration::ZERO,
        }
    }

    fn bypasses_throttle(self) -> bool {
        matches!(self, Self::Alert)
    }
}

/// Per-surface throttle for repeated accessibility announcements.
///
/// Widgets keep one instance for the workflow they announce. The helper tracks
/// lane/key pairs instead of raw text so callers can use stable privacy-safe
/// keys such as `workspace-search-results` while keeping the spoken message
/// user-friendly.
#[derive(Debug, Default)]
pub struct AnnouncementThrottler {
    /// Last accepted announcement time per lane/key pair.
    last_by_key: RefCell<HashMap<String, Instant>>,
}

impl AnnouncementThrottler {
    /// Create a fresh announcement throttler with no recorded announcements.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return whether this lane/key should announce at `now`, updating state
    /// only when the event is accepted.
    pub fn should_announce_at(&self, lane: AnnouncementLane, key: &str, now: Instant) -> bool {
        if lane.bypasses_throttle() {
            return true;
        }

        let storage_key = format!("{lane:?}:{key}");
        let mut last_by_key = self.last_by_key.borrow_mut();
        let Some(previous) = last_by_key.get(&storage_key).copied() else {
            last_by_key.insert(storage_key, now);
            return true;
        };

        if now.saturating_duration_since(previous) < lane.cooldown() {
            return false;
        }

        last_by_key.insert(storage_key, now);
        true
    }

    /// Return whether the lane/key has already accepted an announcement.
    ///
    /// Widget tests use this as a non-mutating probe for paths that must stay
    /// silent, such as info-only progress heartbeats.
    #[cfg(feature = "test-utils")]
    #[must_use]
    pub fn has_recent_announcement_for_test(&self, lane: AnnouncementLane, key: &str) -> bool {
        let storage_key = format!("{lane:?}:{key}");
        self.last_by_key.borrow().contains_key(&storage_key)
    }

    /// Announce through GTK when the lane/key is not currently throttled.
    ///
    /// The return value tells callers whether an announcement was actually
    /// emitted, which keeps widget tests and workflow logging deterministic.
    pub fn announce_if_allowed<W: IsA<gtk4::Accessible>>(
        &self,
        widget: &W,
        lane: AnnouncementLane,
        key: &str,
        message: &str,
    ) -> bool {
        if !self.should_announce_at(lane, key, Instant::now()) {
            return false;
        }

        announce_with_lane(widget, message, lane);
        true
    }
}

/// Bounded per-row metadata used by list and tree factories.
///
/// GTK recycles rows aggressively. Passing all row-specific accessibility data
/// through one value makes bind/unbind code refresh and clear the same fields
/// consistently.
#[derive(Clone, Copy, Debug)]
pub struct RowAccessibility<'a> {
    /// Spoken row label, usually a bounded title or action phrase.
    label: &'a str,
    /// Optional detail that helps distinguish similar rows.
    description: Option<&'a str>,
    /// Whether the row should expose a selected state.
    selected: Option<bool>,
    /// Optional position metadata for rows inside a known result set.
    position: Option<RowPosition>,
}

impl<'a> RowAccessibility<'a> {
    /// Start row metadata with the required label.
    #[must_use]
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            description: None,
            selected: None,
            position: None,
        }
    }

    /// Add a row description.
    #[must_use]
    pub fn description(mut self, description: &'a str) -> Self {
        self.description = Some(description);
        self
    }

    /// Add an explicit selected state.
    #[must_use]
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Add row position metadata for assistive technologies.
    #[must_use]
    pub fn position(mut self, pos_in_set: i32, set_size: i32) -> Self {
        self.position = Some(RowPosition {
            pos_in_set,
            set_size,
        });
        self
    }
}

/// One-based row position metadata for a finite result set.
#[derive(Clone, Copy, Debug)]
struct RowPosition {
    /// One-based position of this row inside the current set.
    pos_in_set: i32,
    /// Total number of rows in the current set.
    set_size: i32,
}

/// Assign an explicit accessible role to a widget.
pub fn set_role<W: IsA<gtk4::Accessible>>(widget: &W, role: gtk4::AccessibleRole) {
    widget.set_accessible_role(role);
}

/// Assign the default accessible role of a custom widget class, in its
/// `class_init` (every instance starts with it; [`set_role`] may still
/// change one instance before its accessible context exists).
pub fn set_class_role<C: gtk4::subclass::widget::WidgetClassExt>(
    klass: &mut C,
    role: gtk4::AccessibleRole,
) {
    klass.set_accessible_role(role);
}

/// Assign the accessible label used as the widget's primary spoken name.
pub fn set_label<W: IsA<gtk4::Accessible>>(widget: &W, label: &str) {
    widget.update_property(&[gtk4::accessible::Property::Label(label)]);
}

/// Assign the accessible description used as secondary spoken context.
pub fn set_description<W: IsA<gtk4::Accessible>>(widget: &W, description: &str) {
    widget.update_property(&[gtk4::accessible::Property::Description(description)]);
}

/// Assign accessible label and description together.
pub fn set_labelled_description<W: IsA<gtk4::Accessible>>(
    widget: &W,
    label: &str,
    description: &str,
) {
    widget.update_property(&[
        gtk4::accessible::Property::Label(label),
        gtk4::accessible::Property::Description(description),
    ]);
}

/// Assign a read-only accessible property when GTK defaults do not express it.
pub fn set_read_only<W: IsA<gtk4::Accessible>>(widget: &W, read_only: bool) {
    widget.update_property(&[gtk4::accessible::Property::ReadOnly(read_only)]);
}

/// Mark multiline text surfaces explicitly when their role alone is ambiguous.
pub fn set_multi_line<W: IsA<gtk4::Accessible>>(widget: &W, multi_line: bool) {
    widget.update_property(&[gtk4::accessible::Property::MultiLine(multi_line)]);
}

/// Assign keyboard shortcut text in GTK's accessible metadata.
pub fn set_key_shortcuts<W: IsA<gtk4::Accessible>>(widget: &W, shortcuts: &str) {
    widget.update_property(&[gtk4::accessible::Property::KeyShortcuts(shortcuts)]);
}

/// Mark controls that open popups or menus.
pub fn set_has_popup<W: IsA<gtk4::Accessible>>(widget: &W, has_popup: bool) {
    widget.update_property(&[gtk4::accessible::Property::HasPopup(has_popup)]);
}

/// Assign the current value text for compact value-like controls.
pub fn set_value_text<W: IsA<gtk4::Accessible>>(widget: &W, value_text: &str) {
    widget.update_property(&[gtk4::accessible::Property::ValueText(value_text)]);
}

/// Reset an accessible property to GTK's default value.
pub fn reset_property<W: IsA<gtk4::Accessible>>(widget: &W, property: gtk4::AccessibleProperty) {
    widget.reset_property(property);
}

/// Set or clear the accessible busy state.
pub fn set_busy<W: IsA<gtk4::Accessible>>(widget: &W, busy: bool) {
    if busy {
        widget.update_state(&[gtk4::accessible::State::Busy(true)]);
    } else {
        reset_state(widget, gtk4::AccessibleState::Busy);
    }
}

/// Set or clear the accessible disabled state when sensitivity alone is not
/// enough for the represented workflow state.
pub fn set_disabled<W: IsA<gtk4::Accessible>>(widget: &W, disabled: bool) {
    if disabled {
        widget.update_state(&[gtk4::accessible::State::Disabled(true)]);
    } else {
        reset_state(widget, gtk4::AccessibleState::Disabled);
    }
}

/// Set or clear the hidden state for alternate layouts that temporarily hide a surface.
pub fn set_hidden<W: IsA<gtk4::Accessible>>(widget: &W, hidden: bool) {
    if hidden {
        widget.update_state(&[gtk4::accessible::State::Hidden(true)]);
    } else {
        reset_state(widget, gtk4::AccessibleState::Hidden);
    }
}

/// Set or clear the invalid state for failed-load and validation surfaces.
pub fn set_invalid<W: IsA<gtk4::Accessible>>(widget: &W, invalid: bool) {
    if invalid {
        widget.update_state(&[gtk4::accessible::State::Invalid(
            gtk4::AccessibleInvalidState::True,
        )]);
    } else {
        reset_state(widget, gtk4::AccessibleState::Invalid);
    }
}

/// Set the expanded state for collapsible controls and rows.
pub fn set_expanded<W: IsA<gtk4::Accessible>>(widget: &W, expanded: Option<bool>) {
    if expanded.is_some() {
        widget.update_state(&[gtk4::accessible::State::Expanded(expanded)]);
    } else {
        reset_state(widget, gtk4::AccessibleState::Expanded);
    }
}

/// Set the selected state for list rows and result items.
pub fn set_selected<W: IsA<gtk4::Accessible>>(widget: &W, selected: Option<bool>) {
    if selected.is_some() {
        widget.update_state(&[gtk4::accessible::State::Selected(selected)]);
    } else {
        reset_state(widget, gtk4::AccessibleState::Selected);
    }
}

/// Set the checked state for a row that represents one of several exclusive choices.
///
/// `Selected` is the wrong state for an `AdwActionRow`: it subclasses
/// `GtkListBoxRow`, whose accessible context owns selection and drops an
/// app-supplied `Selected`. A single-choice option is a radio in ARIA terms, so
/// the caller sets `AccessibleRole::Radio` and this publishes `Checked`.
pub fn set_checked<W: IsA<gtk4::Accessible>>(widget: &W, checked: bool) {
    let state = if checked {
        gtk4::AccessibleTristate::True
    } else {
        gtk4::AccessibleTristate::False
    };
    widget.update_state(&[gtk4::accessible::State::Checked(state)]);
}

/// Set the pressed state for toggles when the visible state is app-owned.
pub fn set_pressed<W: IsA<gtk4::Accessible>>(widget: &W, pressed: bool) {
    let state = if pressed {
        gtk4::AccessibleTristate::True
    } else {
        gtk4::AccessibleTristate::False
    };
    widget.update_state(&[gtk4::accessible::State::Pressed(state)]);
}

/// Reset an accessible state to GTK's default value.
pub fn reset_state<W: IsA<gtk4::Accessible>>(widget: &W, state: gtk4::AccessibleState) {
    widget.reset_state(state);
}

/// Assign a labelled-by relation to one or more visible label widgets.
pub fn set_labelled_by<W: IsA<gtk4::Accessible>>(widget: &W, labels: &[&gtk4::Accessible]) {
    widget.update_relation(&[gtk4::accessible::Relation::LabelledBy(labels)]);
}

/// Assign a described-by relation to one or more visible description widgets.
pub fn set_described_by<W: IsA<gtk4::Accessible>>(widget: &W, descriptions: &[&gtk4::Accessible]) {
    widget.update_relation(&[gtk4::accessible::Relation::DescribedBy(descriptions)]);
}

/// Assign a controls relation from a control to the surface it shows or hides.
pub fn set_controls<W: IsA<gtk4::Accessible>>(widget: &W, targets: &[&gtk4::Accessible]) {
    widget.update_relation(&[gtk4::accessible::Relation::Controls(targets)]);
}

/// Reset an accessible relation to GTK's default value.
pub fn reset_relation<W: IsA<gtk4::Accessible>>(widget: &W, relation: gtk4::AccessibleRelation) {
    widget.reset_relation(relation);
}

/// Apply all item-specific metadata for a recycled row.
pub fn apply_row_accessibility<W: IsA<gtk4::Accessible>>(
    widget: &W,
    metadata: RowAccessibility<'_>,
) {
    set_label(widget, metadata.label);
    if let Some(description) = metadata.description {
        set_description(widget, description);
    } else {
        reset_property(widget, gtk4::AccessibleProperty::Description);
    }

    if let Some(selected) = metadata.selected {
        set_selected(widget, Some(selected));
    } else {
        reset_state(widget, gtk4::AccessibleState::Selected);
    }

    if let Some(position) = metadata.position {
        widget.update_relation(&[
            gtk4::accessible::Relation::PosInSet(position.pos_in_set),
            gtk4::accessible::Relation::SetSize(position.set_size),
        ]);
    } else {
        reset_relation(widget, gtk4::AccessibleRelation::PosInSet);
        reset_relation(widget, gtk4::AccessibleRelation::SetSize);
    }
}

/// Clear row-specific metadata before GTK recycles a row for another item.
pub fn clear_row_accessibility<W: IsA<gtk4::Accessible>>(widget: &W) {
    reset_property(widget, gtk4::AccessibleProperty::Label);
    reset_property(widget, gtk4::AccessibleProperty::Description);
    reset_state(widget, gtk4::AccessibleState::Selected);
    reset_relation(widget, gtk4::AccessibleRelation::PosInSet);
    reset_relation(widget, gtk4::AccessibleRelation::SetSize);
}

/// Apply a recycled `GtkListView` row's spoken label and description.
///
/// `GtkListItem` carries them to the row widget GTK creates (the AT-SPI list
/// item), which is what a screen reader reads; GTK owns the row's selected
/// state and position itself, so only the label and description are applied.
pub fn apply_list_item_row_accessibility(item: &gtk4::ListItem, metadata: RowAccessibility<'_>) {
    item.set_accessible_label(metadata.label);
    item.set_accessible_description(metadata.description.unwrap_or(""));
}

/// Clear a `GtkListView` row's label and description before GTK recycles it.
pub fn clear_row_accessibility_for_list_item(item: &gtk4::ListItem) {
    item.set_accessible_label("");
    item.set_accessible_description("");
}

/// Return a bounded announcement message, preserving UTF-8 character boundaries.
#[must_use]
pub fn bounded_announcement_text(
    message: &str,
    max_chars: lushtext_model::values::CharCount,
) -> Cow<'_, str> {
    let max_chars = usize::try_from(max_chars.as_chars()).unwrap_or(usize::MAX);
    if max_chars == 0 {
        return Cow::Borrowed("");
    }

    if message.chars().count() <= max_chars {
        return Cow::Borrowed(message);
    }

    if max_chars <= 3 {
        return Cow::Owned(".".repeat(max_chars));
    }

    let mut bounded = message.chars().take(max_chars - 3).collect::<String>();
    bounded.push_str("...");
    Cow::Owned(bounded)
}

/// The AT context type that cannot announce (ledger A117).
const TEST_AT_CONTEXT_TYPE: &str = "GtkTestATContext";

/// Whether `GTK_A11Y` selects no accessibility backend, compared as GTK does
/// (case-insensitively, read once: GTK caches the value on first use).
fn accessibility_disabled() -> bool {
    static DISABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DISABLED.get_or_init(|| {
        std::env::var("GTK_A11Y").is_ok_and(|value| value.eq_ignore_ascii_case("none"))
    })
}

/// Whether announcing on `widget` is safe.
///
/// Workaround for a GTK defect (ledger A117, GTK 4.24.1 and `main`):
/// `GtkTestATContext` implements no `announce` vfunc and `GtkATContext` gives
/// it no default, so `gtk_accessible_announce` on a widget whose test context
/// is realized calls a NULL function pointer and kills the process. GTK uses
/// that context under `GTK_A11Y=test`, the backend the widget-test session
/// selects, and also as its fallback whenever no backend builds a context,
/// so a shipped build can meet it too. Nothing listens through a test
/// context, so skipping the call loses no announcement. Under
/// `GTK_A11Y=none` GTK creates no context at all; the gtk-rs
/// `at_context()` binding is non-nullable there, so it is not asked, and
/// `gtk_accessible_announce` returns by itself. Remove this when GTK gives
/// the test context an `announce` and the floor carries the fix.
fn announcement_is_safe<W: IsA<gtk4::Accessible>>(widget: &W) -> bool {
    accessibility_disabled() || widget.at_context().type_().name() != TEST_AT_CONTEXT_TYPE
}

/// Announce a bounded workflow message through GTK.
///
/// Skipped on an AT context that cannot announce (see
/// `announcement_is_safe`, ledger A117).
pub fn announce<W: IsA<gtk4::Accessible>>(
    widget: &W,
    message: &str,
    priority: gtk4::AccessibleAnnouncementPriority,
) {
    if !announcement_is_safe(widget) {
        return;
    }
    let message = bounded_announcement_text(
        message,
        lushtext_model::values::CharCount::from_usize_saturating(DEFAULT_ANNOUNCEMENT_LIMIT),
    );
    widget.announce(message.as_ref(), priority);
}

/// Announce one workflow event through the shared lane-to-priority policy.
pub fn announce_with_lane<W: IsA<gtk4::Accessible>>(
    widget: &W,
    message: &str,
    lane: AnnouncementLane,
) {
    announce(widget, message, lane.priority());
}

#[cfg(feature = "test-utils")]
pub mod test_audit {
    //! Test-only assertions for GTK accessible metadata.
    //!
    //! Widget tests run with the AT bridge disabled, so these helpers use GTK's
    //! own metadata checks instead of querying a live AT-SPI tree.

    use gtk4::prelude::*;

    /// Expected accessible metadata for one widget under test.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct AccessibleAudit<'a> {
        /// Expected accessible role, when the test needs to pin it.
        role: Option<gtk4::AccessibleRole>,
        /// Accessible properties that must be present.
        properties: &'a [gtk4::AccessibleProperty],
        /// Accessible states that must be present.
        states: &'a [gtk4::AccessibleState],
        /// Accessible relations that must be present.
        relations: &'a [gtk4::AccessibleRelation],
    }

    impl<'a> AccessibleAudit<'a> {
        /// Start an empty audit and add role, properties, states, or relations
        /// with the builder methods below.
        #[must_use]
        pub fn new() -> Self {
            Self::default()
        }

        /// Require a specific accessible role.
        #[must_use]
        pub fn role(mut self, role: gtk4::AccessibleRole) -> Self {
            self.role = Some(role);
            self
        }

        /// Require accessible properties to be present.
        #[must_use]
        pub fn properties(mut self, properties: &'a [gtk4::AccessibleProperty]) -> Self {
            self.properties = properties;
            self
        }

        /// Require accessible states to be present.
        #[must_use]
        pub fn states(mut self, states: &'a [gtk4::AccessibleState]) -> Self {
            self.states = states;
            self
        }

        /// Require accessible relations to be present.
        #[must_use]
        pub fn relations(mut self, relations: &'a [gtk4::AccessibleRelation]) -> Self {
            self.relations = relations;
            self
        }

        /// Assert this audit against a GTK accessible widget.
        ///
        /// # Panics
        ///
        /// Panics when any requested role, property, state, or relation is
        /// missing from the widget under test.
        pub fn assert_on<W: IsA<gtk4::Accessible>>(&self, widget: &W) {
            if let Some(role) = self.role {
                assert!(
                    gtk4::test_accessible_has_role(widget, role),
                    "expected accessible role {role:?}"
                );
            }

            for property in self.properties {
                assert!(
                    gtk4::test_accessible_has_property(widget, *property),
                    "expected accessible property {property:?}"
                );
            }

            for state in self.states {
                assert!(
                    gtk4::test_accessible_has_state(widget, *state),
                    "expected accessible state {state:?}"
                );
            }

            for relation in self.relations {
                assert!(
                    gtk4::test_accessible_has_relation(widget, *relation),
                    "expected accessible relation {relation:?}"
                );
            }
        }
    }
}

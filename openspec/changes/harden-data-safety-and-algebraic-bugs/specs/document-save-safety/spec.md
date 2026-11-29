## ADDED Requirements

### Requirement: Save outcomes and session-restore admissions avoid partial optional invariants
`SaveWriteOutcome` SHALL carry a `SavedBodyDisposition` enum and non-optional `SavePayloadPermit`, and `SessionRestoreAdmission` SHALL split `Untitled` from `FileBacked` with its permit so completion paths eliminate runtime `.expect()` and `debug_assert!` invariants.

#### Scenario: Bookmark callbacks and inline alerts stay panic-free and re-entrancy safe
- **WHEN** a bookmark change callback triggers a nested bookmark change or an inline alert dispatches an action
- **THEN** `bookmarks` uses `Rc<dyn Fn()>` cloning before invocation and `info_bar` dispatches through one typed `InlineAlertAction` channel without dropping re-entrant notifications

### Requirement: Plain disposal and language catalog remove unreachable and redundant expect paths
`DisposalOwned` / `DisposalEnvelope` SHALL encode backing permits versus retained lanes in an enum (`DisposalBacking`) with `.transpose()`, and `language_catalog::when_ready` SHALL match `CATALOG` directly without `unreachable!()`.

#### Scenario: Ready language catalog runs callbacks without boxing or unreachable arms
- **WHEN** `language_catalog::when_ready` runs after the catalog has finished loading
- **THEN** it invokes the callback immediately without `Box::new` or an `unreachable!()` match arm

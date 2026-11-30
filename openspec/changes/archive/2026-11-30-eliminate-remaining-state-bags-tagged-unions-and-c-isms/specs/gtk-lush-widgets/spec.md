## ADDED Requirements

### Requirement: ViewportSliceBin and RenderHoldOverlay encode paired flags algebraically
`ViewportSliceBin` SHALL store `content_inset: Cell<Option<f64>>` and `Cell<OuterForwardPhase>` (preserving `sync_epoch`, `OuterBinding`, and `idle_reslice_scheduled`), and `RenderHoldOverlay` SHALL store `Cell<HoldPhase>` (`Idle`, `Covered`, `Warmed`), eliminating correlated `Cell<bool>` pairs and dummy `original_opacity` values.

#### Scenario: Unlearned content inset and idle render hold hold no sentinel values
- **WHEN** `ViewportSliceBin` has not yet learned a non-zero page inset or `RenderHoldOverlay` is idle
- **THEN** `content_inset` is `None` and `RenderHoldOverlay` is `HoldPhase::Idle` with no boolean-pair mismatch possible

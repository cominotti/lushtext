# Delta Specification: gtk-lush-viewport-slice

## MODIFIED Requirements

### Requirement: Adjustment synchronization is bidirectional and loop-free
`ViewportSliceBin` SHALL synchronize outer and child vertical adjustments without feedback loops, watch outer `notify::vadjustment`, validate `overscan` as finite non-negative pixels, short-circuit unchanged `outer-scrolled-window`, and clear stale synchronization state across `unroot()`, `set_child()`, and `dispose()`. Decisions MUST remain GTK-free pure functions covered by unit and property tests.

#### Scenario: Outer scroll moves the slice
- **WHEN** the outer adjustment value changes
- **THEN** the container queues one allocation and the child adjustment value tracks the new slice offset

#### Scenario: Child scroll-to drives the outer scroller
- **WHEN** the child calls `scroll_to` for a row below the current slice
- **THEN** the outer adjustment value changes so that row lies inside the outer viewport, and the child adjustment is then re-derived from the outer value

#### Scenario: A clipped row is still revealed and the scroller then rests
- **WHEN** keyboard focus moves to a row clipped by a few pixels at the slice edge
- **THEN** the outer adjustment moves so the row is fully inside the outer viewport and then does not move again; the outer lands where the re-slice republishes exactly the value the child chose, because the child drops a pending request whenever its adjustment value changes under it

#### Scenario: No re-entrant feedback
- **WHEN** the container sets the child adjustment during its own allocation
- **THEN** the resulting `value-changed` emission does not modify the outer adjustment

#### Scenario: A container below other content leaves the outer scroller alone
- **WHEN** other content in the same outer scroller is drawn above the container, so the published slice offset is clamped to zero while the outer viewport's top edge lies above the container's content
- **THEN** the container reports no scroll request, the outer scroller stays where the user left it, and that content above remains visible

#### Scenario: The user can scroll back to the top
- **WHEN** the outer scroller is returned to its top after being scrolled away
- **THEN** it stays there across subsequent allocations instead of returning to the container's first row

#### Scenario: Two containers in one scroller do not oscillate
- **WHEN** two containers share one outer scroller and it is scrolled to the end of the content
- **THEN** the scroll position settles at that end instead of alternating between positions requested by each container

#### Scenario: A geometry settle is not a request
- **WHEN** the child reconfigures the adjustment's upper or page size during its allocation and its value settles within that correction of the published offset
- **THEN** the outer adjustment is not moved

#### Scenario: A request made while the geometry reconfigures is not dropped
- **WHEN** the child requests a row through `scroll_to` in the same allocation in which it reconfigures the adjustment's upper or page size, and the requested value lies within that correction of the published offset
- **THEN** the requested row ends fully inside the outer viewport once allocations stop
- **AND** the container still reaches rest with its allocation and correction counts no longer growing

#### Scenario: Lifecycle transitions and outer vadjustment swaps stay clean
- **WHEN** `ViewportSliceBin` is unrooted, swaps its child, is disposed, receives a replacement `outer.set_vadjustment`, or receives invalid `overscan` (`NaN`/`INFINITY`/negative)
- **THEN** stale pending outer moves and deferred divergences are cleared, adjustments detach cleanly, the new outer `vadjustment` is observed, and `overscan` stays finite and non-negative without spurious notifications

### Requirement: The slice-bin feedback loop is verified against the axiom ledger
The project SHALL keep a Kani-checked step model of the `ViewportSliceBin` feedback loop calling real `viewport_slice` and `classify_child_scroll` against ledger-axiom child reactions, including the post-publish second `child.allocate` (`allocating == false`) interaction with `child_adjustment_moved`. Reachable residuals MUST become failing GTK tests before fixing and upgrading residuals to proofs.

#### Scenario: Resting loop reaches a fixed point
- **WHEN** no external input occurs for any admissible child behaviour
- **THEN** the model shows the outer value, published offsets, and child values stop changing within two allocations

#### Scenario: A residual becomes reachable
- **WHEN** a consumer, such as a variable-height list, is shown to reach a recorded residual through real GTK
- **THEN** a failing widget test is written first, the fix is applied, and the residual harness becomes a proof

#### Scenario: The learning-frame residual is decided
- **WHEN** the model explores a request applied in the first allocation after inset learning
- **THEN** the result either proves the request is honoured or produces a counterexample, and the counterexample is fixed or recorded with a ledger-cited justification

#### Scenario: Second child allocation interaction is modeled in Kani
- **WHEN** the slice-loop Kani harness exercises a second `child.allocate` after `emitted || wrote_back`
- **THEN** the model reflects `imp.rs`'s `allocating == false` boundary and proves whether a child settle inside that allocation can trigger an unintended outer scroll request

# Delta Specification: cargo-gtk-proof

## MODIFIED Requirements

### Requirement: Tool validates versioned scenario and artifact descriptors
`cargo-gtk-proof` SHALL own its `ArtifactEnvelope` and `ProofStatus` result-envelope types directly and publish and validate versioned machine-readable schema descriptors for visual scenario manifests, expanded cases, comparison reports, animation reports, root summaries, proof-policy metadata, and artifact-summary result envelopes. The tool MUST reject unsupported schema versions and malformed required fields with stable diagnostics.

#### Scenario: Valid scenario schema is accepted
- **WHEN** a scenario manifest declares a supported schema version and includes required fields such as scenario identity, case matrix, capture steps, readiness predicates, protected regions, allowed-changing regions, and pixel anchors when required
- **THEN** schema validation succeeds
- **AND** the expanded case output records the schema/tool versions used

#### Scenario: Unsupported schema version fails clearly
- **WHEN** a manifest, summary, or policy file declares an unsupported schema version
- **THEN** the tool rejects it with `ProofStatus::UnsupportedSchemaVersion` owned by `cargo-gtk-proof`
- **AND** it preserves the offending file path without claiming proof coverage

# document-notes Delta

## ADDED Requirements

### Requirement: Unsaved document-note prose prompts before Escape or dialog dismissal
Pressing `Escape` or dismissing the document-note editor while `NoteEditorPresentation` reports unsaved changes SHALL prompt before discarding typed prose, while dismissing an unmodified note SHALL close immediately.

#### Scenario: Escape on dirty document note prompts before discarding
- **WHEN** the user types changes into a document-note dialog and presses `Escape` or clicks Cancel
- **THEN** a confirmation prompt asks whether to discard unsaved note changes
- **AND** choosing Keep Editing returns to the editor with the typed prose intact while Discard closes without saving

#### Scenario: Escape on clean document note closes immediately
- **WHEN** the user opens a document-note dialog and presses `Escape` without meaningful edits
- **THEN** the dialog closes immediately with no confirmation prompt

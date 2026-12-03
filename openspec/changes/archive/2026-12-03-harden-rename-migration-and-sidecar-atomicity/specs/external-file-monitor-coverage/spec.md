# external-file-monitor-coverage Delta

## ADDED Requirements

### Requirement: Republishing document identity re-arms the live file monitor on the new path
When an editor's backing identity changes via in-app sidebar rename or Save As (`republish_document_identity`), the editor SHALL stop any monitor watching the old path and re-arm `start_file_monitor()` on the new path while suppressing false own-save alerts.

#### Scenario: External edit after sidebar rename triggers changed-on-disk warning
- **WHEN** an open saved file is renamed in the sidebar and another process later modifies the renamed path
- **THEN** the editor detects the external modification on the new path and shows the changed-on-disk alert before `Ctrl+S` can overwrite it

#### Scenario: External edit after Save As triggers changed-on-disk warning without self-save alert
- **WHEN** a tab completes Save As to a new path
- **THEN** its own Save As write produces no false alert, and a subsequent external edit to the new path triggers the changed-on-disk alert

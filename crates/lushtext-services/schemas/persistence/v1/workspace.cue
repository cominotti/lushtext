// SPDX-License-Identifier: GPL-3.0-or-later

// Schema for `KIND_WORKSPACE_STATE` (`workspaces.json`).
// Source of truth: `crates/lushtext-model/src/workspace/mod.rs`.
package persistentjson

#WorkspaceScopeAll: {
	kind!: "all"
}

#WorkspaceScopeWorkspace: {
	kind!:         "workspace"
	workspace_id!: string
}

#WorkspaceScope: #WorkspaceScopeAll | #WorkspaceScopeWorkspace

#WorkspaceScopeAllOpen: {
	kind!: "all"
	...
}

#WorkspaceScopeWorkspaceOpen: {
	kind!:         "workspace"
	workspace_id!: string
	...
}

#WorkspaceScopeOpen: #WorkspaceScopeAllOpen | #WorkspaceScopeWorkspaceOpen

#WorkspaceFolder: {
	id!:   string
	path!: #PathString
}

#WorkspaceFolderOpen: {
	id!:   string
	path!: #PathString
	...
}

#WorkspaceConfig: {
	id!:      string
	name!:    string
	folders!: [...#WorkspaceFolder]
}

#WorkspaceConfigOpen: {
	id!:      string
	name!:    string
	folders!: [...#WorkspaceFolderOpen]
	...
}

#WorkspacesFile: {
	current_scope?: #WorkspaceScope
	workspaces!: [...#WorkspaceConfig]
}

#WorkspacesFileOpen: {
	current_scope?: #WorkspaceScopeOpen
	workspaces!: [...#WorkspaceConfigOpen]
	...
}

#WorkspaceStateV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.workspace-state"
	data!: #WorkspacesFile
}

#WorkspaceStateV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.workspace-state"
	data!: #WorkspacesFileOpen
}

const WORKSPACE = { workspace_id: "ws-1", recovery_generation: "gen-1" };
const WORKSPACE_PATH = "/api/v1/mail/archive-operations/workspace";

const workspaceReply = (workspace = WORKSPACE) =>
  Response.json({ kind: "ArchiveWorkspace", workspace });

module.exports = { WORKSPACE, WORKSPACE_PATH, workspaceReply };

// What check-agent-tools.mjs asks each tool: good calls, wrong ones and ones that are not allowed.
export const CALLS = ({ thread }) => [
  ["t3_project_list", {}],
  ["t3_project_list", { limit: 1, cursor: 0 }],
  ["t3_project_list", { limit: null, cursor: 99 }],
  ["t3_project_list", { limit: 0 }],
  ["t3_project_list", { limit: 1.5 }],
  ["t3_project_list", { limit: "x" }],
  ["t3_project_list", { foo: 1, bar: 2 }],
  ["t3_project_list", { environmentId: "somewhere-else" }],
  ["t3_project_read", {}],
  ["t3_project_read", { projectId: 5 }],
  ["t3_project_read", { projectId: "nope" }],
  ["t3_project_read", { projectId: "project-mcp" }],
  ["t3_thread_read", { threadId: thread }],
];

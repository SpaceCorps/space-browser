// Explicit local-only fixture API; not document.modelContext/window.toolManager.
let counter = 0;
const original = input => {
  counter += input.delta;
  return { value: counter, heading: document.getElementById("summary").textContent };
};
spaceBrowserFixture.registerTool({
  name: "advance-counter",
  description: "Increment the in-memory local demo counter and read its heading.",
  inputSchema: { type: "object", properties: { delta: { type: "integer", minimum: 1, maximum: 5 } }, required: ["delta"], additionalProperties: false },
  outputSchema: { type: "object", properties: { value: { type: "integer" }, heading: { type: "string" } }, required: ["value", "heading"], additionalProperties: false },
  annotations: { requiresUserConfirmation: true, untrustedContentHint: true }
}, original);

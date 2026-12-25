#!/usr/bin/env node
// The stand-in of `claude`, with a memory.
process.env.STANDIN_MEMORY = "1";
await import("../../rust/standins/claude.mjs");

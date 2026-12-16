# Vesta development priorities

These are proposed priorities. Discuss major contributions in an issue before
starting implementation.

1. Validate packaging on clean machines, including upgrades with existing
   preferences and rollback after interrupted downloads.
2. Keep the desktop and MCP plugin hosts compatible with the same v1 fixtures.
   Extend filter cancellation coverage to other long-running callbacks.
3. Benchmark model reuse, long batches and large subtitle edits with reproducible
   inputs. Report output accuracy alongside latency and memory.
4. Define provenance and review rules for a community catalog. Start with
   versioned manifests and explicit user consent.
5. Use feedback from SDK workflows to design desktop provider selection.

See [quality checks](QUALITY.md), the [plugin SDK](PLUGINS.md) and
[contribution guide](../CONTRIBUTING.md).

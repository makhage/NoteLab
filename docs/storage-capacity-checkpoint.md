# Capacity rejection before Markdown writes

This follows the frozen 249-test Create-and-link source. Current work is in
artifacts/storage-capacity-20261116T2200Z. The single user-facing app remains the verified
Create-and-link bundle; no native change or replacement is needed for these headless checks.

The original code checked per-note bytes before a write, but checked notebook note count and
aggregate bytes only while scanning. Four physical fixtures use the actual defaults: 10000 files,
128 MiB of Markdown, and 2 MiB per file. Three before-fix tests reproduced a rejected create/save
that had already persisted the over-limit data. The save changed 1048576 bytes to 1048577 bytes
despite returning an error. Exact-boundary/shrinking behavior passed. Keep capacity-before.log.

The private storage guard now evaluates the resulting canonical corpus from the fresh snapshot
under the existing vault lock. Create checks the additional note slot; save subtracts the old
note's bytes and adds its replacement. Checked arithmetic fails closed. The guard runs before
history backup, staging and destination writes. Exact limits, unchanged saves and shrinking saves
remain allowed. History/recovery are not canonical Markdown entries and do not consume this
budget. Per-note limits, expected-revision checks, exclusive creation, case-correct receipts and
the 10000-note/128-MiB defaults remain intact.

The real-limit tests also cover competing clients for one remaining note slot, edits at the count
limit, recovery drafts after rejected saves, a UTF-8 two-byte note using exactly two released
bytes, empty-file creation at the byte limit, and history restoration that would exceed the current
budget. They serialize the large fixtures within their test process to bound concurrent memory.
Whitespace fixtures retain their full physical/logical file bytes while avoiding needless passage
index duplication. No smaller test policy substitutes for the production limits.

The guard coordinates writers using the vault's existing advisory lock. External programs that
ignore that lock can still change files independently; this does not claim a filesystem-wide
transaction or automatic repair of a notebook that was already over its limits.

Post-fix checks, final release/MCP/package verification and the precise running-versus-packaged
status are pending. Graph layout, retrieval policy, MCP tool schemas, dependencies and native UI
are unchanged. No model/retrieval or rendering-performance improvement is claimed.

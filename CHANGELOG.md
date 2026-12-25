<!-- SPDX-FileCopyrightText: 2026 Blackcat Informatics Inc. -->
<!-- SPDX-License-Identifier: MIT OR Apache-2.0 OR MulanPSL-2.0 -->
# Changelog

All notable changes to PurRAssist are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). All six release
crates share one version.

## [Unreleased]

### Changed

- The minimum supported Rust version is 1.101.

## [0.2.0] - 2026-11-27

All six crates (`purrassist-core`, `purrassist-derive`, `purrassist-syntax`,
`purrassist`, `purrassist-host` and `purrassist-cli`) move to 0.2.0, and the
derive support marker becomes `__DERIVE_ABI_0_2`.

### Highlights

- **Rust crate**: `purrassist` gains new tool-call dialects, a streaming
  recognizer (`ToolCallStream`) and provider event-log reassembly, and the
  workspace moves to the PurRDF 5 crates.
- **MCP server**: `purrassist mcp --root DIR` serves the same tools, now
  including `project_result`.
- **CLI**: the `purrassist` executable returns the same results as MCP for
  every registered tool.

### Added

- `ToolGraph::load` in `purrassist-toolgraph` reads RDF 1.2 text into typed
  tools (`FnO` identity, shapes, annotations, reified parameter hints, execution
  profile and context management) with all-or-nothing `LoadError`s naming subject
  and predicate. Projections outside the field-mask subset are refused.
- `ToolGraph::load` parses through `purrdf_rdf::parse_dataset_controlled` and
  builds the `FnO` catalog through `FnoCatalog::from_dataset_with_control`, so the
  caller's `Governor` bounds source parsing and catalog construction (work,
  scratch storage, cancellation): a recorded exhaustion is `LoadError::Exhausted`, a
  stop is `LoadError::Cancelled`, a native storage failure the governor did not
  record is a `LoadError::Parse` (code `storage`) with its native cause rather than
  a budget claim, and no partial graph escapes. The owned rows, their per-subject
  index, the `FnO` view dataset and the owned `RdfDataset` copy returned by
  `ToolGraph::dataset` are allocated outside the governor's storage account,
  because `PurRDF` offers no governed detach of a retained parse. `UnknownTerm` and
  `UnsupportedConstruct` carry the exact `SourceExtent` of the statement. Only
  Turtle and TriG load; every other media type is `LoadError::Parse` with code
  `unsupported-format`. The loader charges one work unit per 64 native units.
  Measured with a governor's `usage()` after a load:
  On the worked example (9,518 bytes) a load charges 33,191 work units (3.49 per
  source byte) and peaks at 569,829 scratch bytes (59.9 per source byte). On the
  bulk document (the worked example body repeated 114 times under distinct
  prefixes, names and blank-node labels; 1,049,171 bytes) it charges 4,084,594 work
  units (3.89 per source byte) and peaks at 66,933,394 scratch bytes (63.8 per
  source byte). The sizes scale with document shape. Each level has the same
  scratch limit (64 MiB), so whichever of work and scratch is reached first limits
  the admitted size, and a larger document is the explicit `Exhausted` outcome.

  | Effort | Work budget | Admitted Turtle size (measured) | Binding resource |
  | --- | --- | --- | --- |
  | `Exact` | 100,000 | 27,648 bytes (about 27.6 KB) | work |
  | `Quick` | 250,000 | 63,724 bytes (about 63.7 KB) | work |
  | `Standard` | 1,000,000 | 265,429 bytes (about 265.4 KB) | work |
  | `Deep` | 10,000,000 | 1,049,171 bytes (about 1.05 MB) | scratch |
  | `Maximum` | 50,000,000 | 1,049,171 bytes (about 1.05 MB) | scratch |

  The worked example loads at every level; `Deep` and `Maximum` admit the same
  size because the scratch limit is shared.

- Gemma 3 `tool_code` fences recover direct Python keyword calls through
  `gemma3-tool-code.v1` and the native Pythonic codec. Multiple fenced calls
  retain order, ordinary code examples remain content, and `tool_output`
  fences retain their result payloads. Canonical emission uses the same grammar.

- Schema recovery candidate trees retain fallible owners through construction,
  queue discard and final publication. Replacements copy only retained nodes;
  required witnesses and date/time repairs transfer owned values. Shared Search
  moves ambiguous answers into provenance order without cloning candidate trees.
  Source spans, number spellings, answer order and guess semantics are preserved.
  Ledger and queue bookkeeping ownership remain separate contracts.

- GLM 4.5 tool calls use the new `glm-4.5.v1` dialect and `kv-pairs`
  codec. Declared strings retain their bytes, other values use inline JSON,
  repeated parameters preserve collection or ambiguity, and missing or
  misspelled argument tags record costed repairs. Canonical emission checks
  representability against the same codec and exact schema typing.

- Schema assertions admit keyword, route, scalar-length and witness member-name
  scans. Remaining format parsers admit documented scan bounds, regex format
  diagnostics release without publication, and every format outcome checks
  cancellation. Results and witness ordering are unchanged; resource usage
  includes the newly admitted work. Recovery ownership remains separate.

- Qwen3-Coder XML recovery reads a function body element named after a
  declared parameter, written without its `<parameter=NAME>` wrapper
  (`<function=set_note><note>v</note></function>`), as that parameter. Such
  a body used to be a `malformed` rejected attempt. The new rule
  `tool_call.markup.bare-parameter-element` records the repair on each tag.
  It is a single-reading markup repair: `Structural` admits it, and
  `Effort::Exact` refuses it. A body that could be read another way is
  still rejected: an undeclared name, a name bound twice, text outside the
  elements, or markup inside the value.

- `ToolCallStream` in `purrassist-core` recognizes tool calls incrementally
  from a turn that arrives in chunks.
- The `pythonic.v1` dialect reads Python literal keyword calls inside a list.
- Eight special-token-stripped dialect variants are built in, for output whose
  special tokens were removed. They cover the DeepSeek V3, DeepSeek V3.1,
  Harmony, Hermes, Kimi K2, Llama 3 JSON, Mistral v11 and Mistral v3 families,
  and each is named by its parent dialect with the suffix `-stripped.v1`. The
  set of built-in dialects is now twenty-three.
- Provider event logs reassemble into tool calls. Set `input_format` to
  `anthropic-events` or `openai-chat-events` and the batch result carries the
  admitted log, transport faults and the reconstructed message's recovery.
- The `project_result` tool validates a complete JSON result against its output
  schema, applies a closed context field mask, and emits a checked JSON Lines
  artifact, over MCP and the CLI. The registry holds 32 tools, one more than
  0.1.0.

### Changed

- The unpublished tool-graph crate depends on the released `purrdf-core`,
  `purrdf-lex`, `purrdf-rdf` and `purrdf-shapes` crates at exactly `=5`
  (resolving 5.0.1) instead of a Git revision. The lock has no Git source and
  holds one PurRDF major, and the dependency inventory, baseline and license
  notices record the registry packages. Vocabulary admission retains the typed
  namespace construction error as the error source.
- PurRDF 5 records runtime loss occurrences as typed `site`, `subject` and
  `detail` members in place of one `location`. The tool-graph ledgers carry the
  source tool, shape, rule or reifier as a typed IRI or blank-node subject, and
  the named member as a `member` detail. Blank-node subjects carry their label
  and, outside the default scope, their scope. The rendered ledger JSON is
  schema version 2.
- PurRDF 5 changes every canonical RDF document and digest. Only the
  tool-graph crate depends on PurRDF; no other workspace crate does. The
  tool-graph crate stores and publishes none of them and compares none against a recorded value: RDF dataset
  equivalence checks in the manifest round trip and the generated round trip
  use the 5 canonicalization and are unchanged in outcome. The JSON-LD schema
  compiler canonicalizes its input graphs under the 5 form to derive a
  compilation key, which changes; the tool-graph crate discards that key. The
  compiled schema document, the OpenAPI document apart from its
  `info.version`, which names the emitting PurRDF release, the MCP manifest
  golden, the `SHA-256` policy transcript identities, the `SHA-256` digests of
  bound policy dependency files and the compact-signature goldens are unchanged
  serializations, and none is a PurRDF canonical digest. The specified bundle
  digest (the `BLAKE3` identity of a bundle that packs the canonical graph digest) is not yet produced by this
  repository, so no stored value moves; an implementation records it under the
  5 form.

- Hostname and email formats now own temporary Unicode mapping, normalization,
  Punycode and label storage, admitting scans, table lookups and buffer movement.
  Normalization retains one algorithm for ordinary and governed callers, with
  stable combining-class ordering and an explicit decomposition stack. Email
  reuses governed IP validation; IPv6 parses borrowed groups, and both IP formats
  admit documented scan bounds. Format results and Unicode data are unchanged;
  usage counters and finite-budget refusals reflect the admitted operations.

- Witness candidates now retain owned JSON trees through selection and final
  revalidation, preserving literal spelling and source spans. Rejected and
  refused candidates release their storage; completed public witnesses retain
  their admission. Both pattern engines transfer owned results to schema
  generation. Required-property recovery explicitly adopts completed witnesses
  into its existing retained-candidate contract; later search retention and
  general assertion computation remain separate.

- Exact numeric divisibility admits normalization, exponent arithmetic,
  factor removal and remainder work through the caller governor. Temporary
  arithmetic storage releases on success or refusal; zero-divisor diagnostics
  retain only completed output. Shared decimal appends also admit buffer
  relocation. Witness numeric type and bound checks reuse governed operations.
  Numeric precision and error text are unchanged; usage counters
  and finite-budget refusal points reflect the admitted operations.

- Evaluator reports now own their strings, annotations and collection storage
  until publication or discard. Internal witness/recovery checks release reports;
  public validation retains completed output. Recovery moves format evidence,
  deduplicates owned pattern records and reserves final publication slots before
  committing observations. Late refusal and cancellation preserve committed
  records and validation indices without allocating during finalization. Answers,
  rankings, guess semantics and diagnostic text are unchanged; resource counters
  and finite-budget refusal points reflect the newly admitted operations.

- Schema evaluation now owns recursion keys and transient paths with fallible
  storage, admitting comparisons, copies, lookup and relocation work. Active
  and dynamic-scope entries unwind on refusal; caller/native depth checks bound
  recursion. Shared array-layout child resolution also governs recovery callers.
  Pointer and cycle-diagnostic text remain unchanged. The obsolete dependency-key
  lease is removed.

- Final witness refutations now admit evidence entries, copying work and
  fallible output storage before atomic publication. Internal contradiction
  branches and required-property recovery carry static reasons without
  allocating public refutation evidence. Public reason/evidence fields are
  unchanged; resource refusal releases temporary publication storage and never
  becomes an unsatisfiability claim.

- Witness preparation and branch state now borrow immutable schema operands and
  retain fallible owners for synthesized lists, snapshots and cycle paths.
  Scans, copies, lookup and exact numeric comparisons share the caller governor;
  recursive preparation and continuations enforce caller/native depth limits.
  Resource refusal remains distinct from unsatisfiability. Shared dependency
  views also govern evaluator and recovery callers. Candidate construction,
  evaluator storage and witness-value publication remain separate contracts.

- Cold schema compilation no longer retains a spelling-based storage allowance.
  Actual schema owners release on drop or resource refusal, and intermediate
  pattern diagnostics remain owned until the final error is published.

- Strict JSON parsing now owns decoded strings, exact number spellings and
  container buffers until document publication or release. Schema compilation
  retains root and referenced documents and releases temporary meta-schemas and
  partial failures. Resource usage now reflects buffer growth and relocation;
  parsed values, duplicate ordering, spans and numeric spellings are preserved.

- Breaking: `grammar::edit::EditOperator` gains the variant
  `BareParameterElement`, so exhaustive matches no longer compile.
  `grammar::edit::OPERATOR_COUNT` and `OPERATORS.len()` go from 46 to 47, and
  `tool_call::rules::RULE_COUNT` grows by one.

### Fixed

- Schema evaluation honors the caller's depth limit above 256, preserving
  reference and applicator frame counting. The default limit remains 128;
  callers raising it must provide enough native stack for recursive evaluation.
  Private depth counters prevent overflow before refusing an excessive frame.

- Schema compilation retains fallible, release-owned indexes and location
  metadata. Balanced indexes admit actual lookup and insertion paths; initial
  ordered routes and child tables are assembled directly. Temporary buffers
  release after construction, and completed index storage releases with its
  schema. Parsed JSON storage remains a separate resource contract.

- Compiler linkage, validation, witness generation and recovery share governed
  URI and reference resolution, including pointer decoding and dynamic scopes.
  Native resource refusals remain distinct from malformed references. Work and
  scratch counters, and therefore finite-budget refusal points, change to
  reflect the admitted operations and retained owners. Compiler keyword and
  vocabulary checks now admit lookups, temporary duplicate sets, exact numeric
  classification and diagnostics instead of a blanket Work allowance. Buffer
  growth admits relocation, and decoding reserves known bounds before writing.

- Remove artifact-size measurement, reporting and qualification limits. Resource
  qualification retains runtime, memory, correctness and build-time checks.

- Recursive schema recovery factors certified independent mandatory array wraps
  through shared schema/occurrence states, avoiding combinations of unrelated
  unwraps. Minimum costs are solved before choosing edits; the existing search
  still validates and publishes the result and retains the same accepted wrap
  evidence, losses, ordering and source spans. Work and candidate accounting now
  include chart preparation, including unsuccessful certification, and omit
  discarded combinations. Rejected validation diagnostics and finite-budget
  exhaustion points change with that exploration. The certificate currently
  covers static references and typed
  object/array/string products with guesses disabled. Coupled constraints,
  ambiguous optimal transformations, decoded strings and unproved name or
  relocation interactions retain the exact joint search; no universal polynomial
  complexity claim is made for that fallback.

- Refresh CLI and MCP receipt usage fixtures after governed schema bundle
  identity hashing. The captured responses change only numeric usage counters;
  requests, answers, schema identities and transformation evidence are unchanged.

- Rejected tool-call spans retain only demonstrated markup before a reasoning
  marker. Resynchronized groups report each rejected part's own failure.
  The fresh call-body oracle has regression seeds and an injected-overrun
  check. Hosted fuzzing stops on every probe panic.

### Known limitations

This remaining limitation was recorded on 2026-11-27. The 0.2.0 release
accepts it without blocking publication. The list matches its single
source, [known-limitations.json](docs/known-limitations.json);
`scripts/check-docs.py` compares the two. The other limitations recorded for
0.1.0 are resolved: the audit of the earlier tool-call work, the cost of
restarted DeepSeek-V3.1 sections, the repair search's work charging and the
special-token-stripped dialect variants.

- [#309](https://github.com/Blackcat-Informatics/purrassist/issues/309) Tool-call recovery: CLI streaming mode, MCP progress and the unfinished stream guarantees. There is no CLI `--stream` option and no MCP progress reporting for recovery, and the live semantic-prefix equivalence and semantic-search revision guarantees of `ToolCallStream` remain unfinished.

## [0.1.0] - 2026-10-13

The first release: six crates, one recovery engine, and three ways to use it.
The [release procedure](docs/RELEASE.md) records the publication gates.

### Highlights

- **Rust crate**: `purrassist` is the Rust interface. It re-exports the pure
  engines, the syntax integration and the derives, so
  `Schema::compile(..).recover(..)` returns an outcome (resolved, best guess,
  ambiguous or unresolved) with a receipt of what changed. Typed tool
  definitions derive from Rust structs and enums with
  `#[derive(ToolDefinition)]` and `#[derive(ToolEnum)]`. See the
  [crate README](crates/purrassist/README.md).
- **MCP server**: `purrassist mcp --root DIR` serves every tool over
  newline-delimited JSON-RPC on stdio. It handles cancellation while tools run
  and admits at most four active tool calls. See the
  [tool reference](docs/TOOLS.md).
- **CLI**: the `purrassist` executable offers `decode`, `validate`, `match`,
  `recover-tool-calls`, `call` and `mcp`. `purrassist call TOOL --root DIR`
  invokes the same operation as MCP, and a test checks that the CLI and MCP
  results are identical for every registered tool. See the
  [README](README.md#one-engine-three-interfaces).

### Crates

Release order:

| Crate | Role |
|---|---|
| `purrassist-core` | The pure recovery, matching, schema, Markdown and tool-call engines, with zero third-party runtime dependencies. |
| `purrassist-derive` | Zero-dependency `#[derive(ToolDefinition)]` and `#[derive(ToolEnum)]`. |
| `purrassist-syntax` | Isolated Tree-sitter grammar integration for source inspection and validated repairs. |
| `purrassist` | The Rust facade that re-exports the engines and the derives. |
| `purrassist-host` | Root-scoped files, journaled replacement and the shared tool registry behind the CLI and the MCP server. |
| `purrassist-cli` | The `purrassist` executable: the CLI and the stdio MCP server. |

### Capability areas

- **JSON recovery**: nested unwrapping, syntax repair, approximate keys and
  enums, stringified values and whole-schema validation against Draft 2020-12
  (the default) or Draft-07, with invented values produced by a first-party
  witness-generation algebra. See the
  [implementation contract](docs/IMPLEMENTATION.md).
- **Matching**: Unicode, lexical, Levenshtein, Damerau-Levenshtein, English
  Soundex, alias and contextual path matching, explicit semantic domain rules,
  and caller-supplied embedding similarity. No model is required, loaded or
  contacted by default.
- **Evidence receipts**: every recovery, matching, Markdown and edit-plan
  result carries its sources, spans, transforms, alternatives, losses and
  inferences. The receipt wire format is described by
  [receipt.schema.json](docs/schema/receipt.schema.json).
- **Markdown and edits**: source-preserving CommonMark/GFM parsing and
  rendering, structural section, list, table and reference operations, bounded
  fuzzy replacement, relocatable unified diffs and exact-byte undo. See
  [plan application](docs/EDIT-APPLICATION.md).
- **Syntax inspection**: Python, Rust, JavaScript/JSX and TypeScript/TSX
  grammar inspection and validated punctuation repairs. Grammar acceptance does
  not prove program correctness.
- **Files**: root-scoped, journaled single-file replacement and conditional
  undo for cooperating writers, with explicit multi-file outcomes. It is not a
  sandbox against hostile processes.
- **Tool-call recovery**: recovery of the tool calls of one model turn from raw
  output, across twelve built-in dialects, with itemized repairs and
  conservative guards for mutating tools. See
  [tool-call recovery](docs/tool-calls/README.md).
- **Helpers and limits**: resumable helper request/response adapters
  ([helpers](docs/HELPERS.md)), caller-owned cancellation
  ([cancellation](docs/CANCELLATION.md)) and finite, explicit resource budgets
  ([resources](docs/RESOURCES.md)). Exhaustion is reported, never a success.

Executable evidence and its limits are in the
[qualification record](docs/QUALIFICATION.md).

### Compatibility

- Rust edition 2024, minimum supported Rust version (MSRV) 1.98.
- `purrassist-derive` and `purrassist-core` must share a `major.minor` version;
  their patch versions may differ. Generated code references
  `purrassist_core::tool_call::__DERIVE_ABI_<major>_<minor>`, so a patch release
  must not change what generated code needs from core: such a change requires a
  minor version bump, which renames the marker. See the
  [release procedure](docs/RELEASE.md).
- JSON Schema Draft 2019-09, draft-06 and earlier dialects are rejected at
  compilation.

### Known limitations

These issues were open on 2026-10-12 and were accepted for the 0.1.0
release published on 2026-10-13. This historical list records that release;
the preceding section tracks the current source.

- [#6](https://github.com/Blackcat-Informatics/purrassist/issues/6) Tool-call fuzz: finish the rejected-span oracle failures left at the #3 merge. A plain tool-call fuzz campaign stops at the first rejected-span oracle panic, so the default `make fuzz` fails there.
- [#7](https://github.com/Blackcat-Informatics/purrassist/issues/7) Audit the unreviewed #3 stage-3 commits and close the F14/F19 rule's known limits. Some commits of the #3 tool-call work were merged without an audit, and the known limits of the F14/F19 rule remain open.
- [#10](https://github.com/Blackcat-Informatics/purrassist/issues/10) Tool-call recovery: restarted DeepSeek-V3.1 sections cost quadratic work and super-quadratic time. A turn with many restarted DeepSeek-V3.1 sections costs quadratic work and super-quadratic time.
- [#11](https://github.com/Blackcat-Informatics/purrassist/issues/11) Tool-call recovery: repair search under-charges work on mutated free-form-item turns (seconds for 192 bytes). One 192-byte mutated turn takes about 5 s in a release build, so the default `make fuzz` exceeds its timeout on `tool-call-ref`; the CLI and MCP sized budget ends it explicitly in 0.3 s.
- [#12](https://github.com/Blackcat-Informatics/purrassist/issues/12) Tool-call recovery: add the pythonic.v1 dialect and pythonic codec. `pythonic.v1` is not built in, so its call markup is not recovered as a tool call.
- [#13](https://github.com/Blackcat-Informatics/purrassist/issues/13) Tool-call recovery: add the glm-4.5.v1 dialect and kv-pairs codec. `glm-4.5.v1` is not built in, so its call markup is not recovered as a tool call.
- [#14](https://github.com/Blackcat-Informatics/purrassist/issues/14) Tool-call recovery: add the gemma3-tool-code.v1 dialect. `gemma3-tool-code.v1` is not built in, so its call markup is not recovered as a tool call.
- [#16](https://github.com/Blackcat-Informatics/purrassist/issues/16) Tool-call recovery: streaming recognizer (ToolCallStream, stable-prefix events, CLI --stream, MCP progress). There is no `ToolCallStream`, no stable-prefix events, no CLI `--stream` option and no MCP progress reporting for recovery.
- [#17](https://github.com/Blackcat-Informatics/purrassist/issues/17) Tool-call recovery: reassemble provider streaming events (Anthropic SSE tool_use, OpenAI tool_calls deltas). Anthropic SSE `tool_use` and OpenAI `tool_calls` delta streams are not reassembled into a turn.
- [#18](https://github.com/Blackcat-Informatics/purrassist/issues/18) Tool-call recovery: special-token-stripped dialect variants (*-stripped.v1). Dialect variants for output whose special tokens were stripped (`*-stripped.v1`) are not built in.

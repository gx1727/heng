# Heng (衡)

> **Rules have measure; implementations have bounds.** (规则有衡，实现有界。)

Heng is a general-purpose programming language for **human + AI development**. Business invariants, legal state transitions, and side-effect boundaries are written as **compiler-enforced contracts** rather than comments: humans own `intent` / `contract` / `effects`, AI generates and iterates on `impl`, and the compiler acts as the referee.

[![CI](https://github.com/gx1727/heng/actions/workflows/ci.yml/badge.svg)](https://github.com/gx1727/heng/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.98%2B-orange.svg)](#development)

[中文](README.md) · [Design Overview](docs/design/overview.md) · [v0.1 Language Spec (Chinese)](docs/design/spec-v0.1.md) · [Implementation Plans (Chinese)](docs/plans/)

> **Status: v0.1 prototype.** M0–M4 are complete (see [Status and roadmap](#status-and-roadmap)). User manual: [docs/guide.md](docs/guide.md) (Chinese).

## Why Heng

The bottleneck for AI-written code is no longer whether it can be produced, but whether it is safe to ship. Heng's bet:

- **Shift the primary safety guardrail from memory safety to business contracts.** Instead of ownership and borrow checking, Heng relies on refined types, contracts (`requires` / `checks` / `ensures`), an `effects` allow-list, and state machines. The goal is to turn AI failure modes from borrow-checker errors into business-semantics errors caught at compile time.
- **Rules decide what is allowed; implementations decide how.** `impl` blocks can be generated and rewritten by AI, while `contract` and `effects` cannot be quietly loosened.
- **Contracts are not comments.** Uncovered writes, undeclared side effects, and illegal state transitions are rejected by `hengc check`; runtime contract assertions include `before` / `after` context.
- **The v0.1 backend is Rust.** `hengc build` emits a standalone Rust project and produces a native executable. Contract and effect semantics live in the HIR; Rust is simply the first backend.

## Current capabilities

The prototype currently provides:

- **Frontend and HIR**: refined `type`s, `schema` entities, `enum`, `state` machines with legal transitions, and `rule` blocks (`intent` / `idempotency` / `context` / `contract` / `effects` / `impl`) plus `transaction` blocks.
- **Static checking**: all 15 diagnostic codes in the v0.1 spec (`E101`, `W102`, `W103`, `W104`, `E201`, `E202`, `E301`, `E401`–`E405`, `E501`–`E503`), covering illegal transitions, undeclared effects, early returns inside transactions, unverifiable or under-covered contracts, and contradictory or redundant `requires`.
- **Runtime and codegen**: Rust backend, in-memory / SQLite / PostgreSQL storage backends, optimistic locking (`expected_version`), transactions with `on_abort` rollback, outbox enqueueing, and contract assertion context.
- **AI loop**: `hengc new rule` skeletons, `hengc coverage` (computed from real test artifacts via `// hengc-contract:` marks), `hengc spec test` (contract-derived boundary tests), `--fill` gap-only generation, `--features proptest` property tests.
- **Dual views & impact**: `hengc view` (`arch` for humans / `impl` for AI, with Mermaid state and data-flow diagrams), `hengc impact` (which rules depend on an entity/state/type).
- **Incremental checking**: `hengc check` with a binary cache (`~/.cache/hengc`), `--stats` / `--no-cache`; incremental results are identical to full runs.
- **LSP**: `hengc lsp` (diagnostics, completion, definition, hover, document symbols, project-wide cross-file diagnostics); project-wide diagnostics match `hengc check`, including the `service` / `function` / `modules` program-level checks (`E602`–`E610`, `E701`–`E704`, `E801`–`E806`, `W120`).
- **CLI**: `check`, `contract`, `coverage`, `build`, `spec test`, `new rule`, `new project`, `view`, `impact`, `lsp`, with deterministic JSON output for diagnostics and reports.
- **Project model**: a `heng.toml` manifest (name / storage backend / entry mode / service config / source list); every command accepts `--project` and auto-discovers `heng.toml` in the current directory; `hengc new project` scaffolds a project.
- **Declarative HTTP services**: a `service` block in `.heng` exposes a rule as an HTTP route (method / path template / explicit parameter binding / error variant → status code mapping); the consistency of routes, parameters and error mappings is checked **at compile time** (`E602`–`E610`); `hengc build` produces a program that serves HTTP by default, with zero external dependencies.
- **`function` and loops**: pure computation units `function` (callable from rules, with `requires` / `ensures`; `db.*` / `transaction` / calling a rule are rejected at compile time via `E701`–`E703`); statement-level `while` / `for` (integer ranges and `List<T>` values) / `break` / `continue` and assignment `x = e`; local bindings are mutable by default.
- **Modules and visibility**: one `.heng` file = one module (module name = file stem); `pub` exports top-level declarations, `import <module>;` declares dependencies and `import <module> as m;` is a namespace import (qualified access `m.Sku` / `m.OrderStatus.Placed` / `m.Doubled(x)`); referencing a private declaration or forgetting an import is rejected at compile time (`E801`–`E806` / `W120`).

Capabilities not yet implemented are listed in [Status and roadmap](#status-and-roadmap).

## Quick start

Want to see it end to end first? One command runs the whole toolchain (check → contract → views → build → run → SQLite persistence → contract tests → coverage):

```bash
bash demo/run.sh
```

Demo sources live in [`demo/ledger.heng`](demo/ledger.heng) (stock reservation + account payment) and [`demo/counter.heng`](demo/counter.heng) (persistence demo).

Requires Rust 1.98 or newer.

```bash
git clone git@github.com:gx1727/heng.git
cd heng

# Install into ~/.cargo/bin (to try it without installing, replace `hengc` below with `cargo run -p hengc --`)
cargo install --path crates/hengc
```

```bash
# Static check: no output and exit code 0 means clean
hengc check examples/valid_reserve_stock.heng

# Diagnostics: an illegal transition reports E101 (along with W103 here)
hengc check examples/e101_invalid_transition.heng

# JSON diagnostics for AI and tooling
hengc check --format json examples/e201_undeclared_effect.heng

# Classify requires clauses: satisfied / unsatisfiable / runtime
hengc contract examples/valid_reserve_stock.heng

# Contract coverage: which writes are not yet covered by ensures
hengc coverage examples/valid_reserve_stock.heng

# Generate a contract skeleton (never overwrites an existing file)
hengc new rule --name ShipOrder --in examples

# Generate a Rust project and compile a native binary (in-memory backend by default)
hengc build --out /tmp/heng-out examples/valid_reserve_stock.heng
/tmp/heng-out/target/debug/heng_app

# SQLite backend (rusqlite is fetched on the first build)
hengc build --db sqlite --out /tmp/heng-sqlite examples/valid_reserve_stock.heng
HENG_DB_PATH=/tmp/heng.db /tmp/heng-sqlite/target/debug/heng_app

# PostgreSQL backend (postgres is fetched on the first build; HENG_PG_URL sets the connection string)
hengc build --db postgres --out /tmp/heng-pg examples/valid_reserve_stock.heng
HENG_PG_URL="host=localhost port=5432 user=postgres password=postgres dbname=heng" \
  /tmp/heng-pg/target/debug/heng_app

# Fill coverage gaps: generate only the contract tests not yet covered
hengc spec test --fill /tmp/heng-out/tests --out /tmp/heng-out examples/valid_reserve_stock.heng

# Dual views / impact analysis / LSP
hengc view examples/valid_reserve_stock.heng                 # architecture/contract view (for humans)
hengc view --mode impl examples/valid_reserve_stock.heng     # implementation/evidence view (for AI)
hengc impact Sku examples/valid_reserve_stock.heng           # which rules change when Sku changes
hengc lsp                                                    # language server (stdio)
```

# Project manifest + declarative HTTP service
hengc new project --name orders --in /tmp/orders             # writes heng.toml + src/main.heng
# Declare a service block in src/*.heng:
#   service Orders { route POST /orders/{order_id}/items -> PlaceOrder {
#     path order_id: OrderId; body qty: Quantity;
#     error OutOfStock -> 409; error NotFound -> 404; } }
hengc build --project /tmp/orders/heng.toml --out /tmp/orders/out
/tmp/orders/out/target/debug/orders                        # starts the HTTP service (127.0.0.1:8080)
curl -X POST http://127.0.0.1:8080/orders/1/items -d '{"sku_id":"1","qty":1}'
```

A complete order-service example lives in [`demo/orders/`](demo/orders/); step 11 of `bash demo/run.sh` actually runs it.

## CLI overview

| Command | Purpose |
|---|---|
| `hengc check [--format text\|json] <files>...` | Frontend-only static checks (no cargo, no database); exits 1 if there are errors |
| `hengc contract [--format text\|json] <files>...` | Classifies each `requires` clause as always true, unsatisfiable, or runtime-checked; exits 1 if any is unsatisfiable |
| `hengc coverage [--format text\|json] <files>...` | Reports contract coverage per rule and lists uncovered gaps |
| `hengc build [--out <dir>] [--db memory\|sqlite\|postgres] <files>...` | Emits a Rust project and runs `cargo build`; defaults to `heng-out/`; zero-dependency unless `--db` pulls a driver |
| `hengc new rule --name <Name> [--in <dir>]` | Scans a directory for `.heng` files and writes a zero-diagnostic rule contract skeleton; refuses to overwrite |
| `hengc new project --name <Name> [--in <dir>]` | Writes a project skeleton (`heng.toml` + `src/main.heng`); refuses to overwrite |
| `[--project <heng.toml>]` (all commands) | Use the project manifest as the input source (sources, backend, entry mode); mutually exclusive with positional files; auto-discovered in the current directory when omitted |

## A taste of the language

The snippet below is excerpted and simplified from [`examples/valid_reserve_stock.heng`](examples/valid_reserve_stock.heng):

```heng
state ReservationStatus {
  Pending;
  Reserved;
  Released;
  Consumed;

  transitions {
    Pending  -> Reserved;
    Pending  -> Released;
    Reserved -> Consumed;
    Reserved -> Released;
  }
}

rule ReserveStock(
  sku_id: SkuId,
  order_id: OrderId,
  qty: Quantity
): Result<ReservationStatus, ReserveError> {
  intent {
    "Idempotently reserve stock per order and SKU; decrement inventory, transition state, and enqueue an outbox event in one transaction."
  }

  idempotency {
    key: (order_id, sku_id);
    match_fields: [qty];
    replay: return_previous_result;
  }

  context {
    sku_before: Option<Sku> = db.Sku.get(sku_id);
  }

  contract {
    requires(qty >= 1);
    checks { sku_before.is_some(); }
    ensures(result.is_ok() implies
      sku_after.available_qty == sku_before.available_qty - qty);
  }

  effects {
    write(db.Sku, by: sku_id, max_rows: 1, versioned);
    emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
  }

  impl @ai {
    // ...
  }
}
```

See [`examples/`](examples/) for the complete example. `e101_*`, `e201_*`, `e301_*`, `e404_*`, and `e405_*` demonstrate errors rejected statically; `malformed.heng` demonstrates that malformed input never panics the checker.

## Repository layout

```text
.
├── crates/hengc/           # hengc: frontend, static checks, HIR, codegen, runtime
│   ├── src/
│   └── tests/
├── examples/               # .heng examples, including deliberate errors
├── docs/
│   ├── design/             # design overview, v0.1 spec, naming, direction
│   ├── prototype/          # original Rust checker prototype
│   └── plans/              # milestone implementation plans (historical)
├── Cargo.toml              # cargo workspace
├── README.md               # Chinese README
└── LICENSE                 # Apache-2.0
```

## Status and roadmap

| Milestone | Scope | Status |
|---|---|---|
| M0 Foundation | cargo workspace, frontend skeleton, `hengc check`, initial diagnostics | Done |
| M1 Static guardrails | refined types, state machines, effects allow-list, contract verifiability, full diagnostic codes | Done |
| M2 Executable | HIR, Rust codegen, transactions / optimistic locking / outbox, memory and SQLite backends, native binary | Done |
| M3 AI loop | JSON diagnostics, contract coverage, failure context, contract skeleton generation, Spec-to-Test, gap-filling tests | Done |
| M4 Experience | Incremental checking (binary cache), dual views, impact analysis, LSP (with project index) | Done |
| M5 Real services | `heng.toml` project model, declarative `service` blocks, zero-dependency HTTP service, order-service example | Done |
| M6 Language (first cut) | `function` (pure + `E701`–`E703`), `while` / `for` / `break` / `continue` / assignment / ranges, `let mut` codegen | Done |
| M6 Language (second cut) | Modules & visibility: file = module, `pub` exports, `import` dependencies, `E801`–`E805` / `W120` | Done |
| M6 Language (third cut) | `import … as` aliases and qualified access (`m.Sku` / `m.OrderStatus.Placed` / `m.Doubled(x)`), `E806` | Done |
| M6 Language (fourth cut) | LSP project diagnostics wired to `service` / `function` / `modules` program-level checks | Done |

Not yet implemented from the design: `function` declarations, module `import`, loop/closure expressions, user-defined generics and traits. The [design overview](docs/design/overview.md) and [v0.1 spec](docs/design/spec-v0.1.md) (both in Chinese) are authoritative.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same three commands. Integration tests generate and compile Rust projects (including the SQLite backend), so the first run needs network access to fetch `rusqlite`.

## Documentation

- [Design overview](docs/design/overview.md) — goals, non-goals, and key design decisions (Chinese).
- [v0.1 language spec](docs/design/spec-v0.1.md) — syntax, semantics, and diagnostic codes (Chinese).
- [Naming and positioning](docs/design/positioning.md) (Chinese).
- [Direction](docs/design/direction.md) and [design direction](docs/design/design-direction.md) (Chinese).
- [Rust checker prototype](docs/prototype/rust-checker-prototype.md) (Chinese).
- [Implementation plans](docs/plans/) — historical milestone plans; paths and checkboxes reflect the time of writing, not current code.
- [Documentation index](docs/README.md) (Chinese).

## License

[Apache License 2.0](LICENSE).

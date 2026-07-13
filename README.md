# CreatorPesa Contracts

[![Contract CI](https://github.com/CreatorPesa/Contracts/actions/workflows/ci.yml/badge.svg)](https://github.com/CreatorPesa/Contracts/actions/workflows/ci.yml)

Soroban smart contracts written in Rust powering CreatorPesa's decentralized core — sponsor/creator escrow with a dispute window, an atomic Payment Splitter, and a public, verifier-writable Creator Registry.

This repo implements the on-chain `contracts` layer of CreatorPesa. `frontend` and `backend` are separate repositories.

## Implementation Status

This is an intentional **~70% scaffold**: all three contracts have complete storage/error/event design and working core logic for their primary lifecycle plus key rotation, backed by a real, currently-passing test suite (34 tests) and a clean `cargo clippy -D warnings` / `cargo fmt --check`. What's explicitly deferred to a follow-up pass is marked `todo!()` in the code with a doc comment, not silently missing:

| Area | Status |
|------|--------|
| Escrow: `fund`, `attest_delivery`, `raise_dispute`, `release`, `resolve_dispute`, `refund`, `get_deal` | ✅ Implemented + tested |
| Escrow: `set_verifier` (key rotation) | ✅ Implemented + tested — single-step, current verifier signs |
| Escrow: `resolve_by_agreement` (mutual sponsor+creator resolution) | ⏳ Stub — needs an on-chain multi-sig design decision |
| Splitter: `configure_splits`, `distribute`, `get_split_config`, `remove_splits` | ✅ Implemented + tested |
| Registry: `initialize`, `register_creator`, `get_creator`, `is_verified` | ✅ Implemented + tested |
| Registry: `set_verifier` (key rotation) | ✅ Implemented + tested — single-step, current verifier signs |
| Escrow ↔ Registry coupling (require verified creator to fund a deal) | ⏳ Not built — deliberate scope cut for this pass |
| Adversarial tests (reentrancy patterns, split fuzzing, dispute-timing races) | ⏳ Not built — only happy-path + core auth/validation failures are covered |
| Deploy scripts wired to real networks / tracked per-environment addresses | ⏳ Placeholder shape only (`scripts/deploy.sh`) |
| External audit | ⏳ Not done — required before mainnet funds exceed testnet scale |

**Key rotation is single-step, not propose/accept**: the current verifier signs `set_verifier(current, new)` and `new` takes over immediately. A typo'd `new` address has no on-chain recovery path — callers must double-check it off-chain before submitting. Two-step (propose/accept) rotation is real future hardening, deferred to keep this pass's storage layout unchanged.

## Overview

CreatorPesa lets African video creators get paid directly by fans and sponsors — via mobile money, bank transfer, or crypto wallet — instead of depending solely on AdSense. This repo is the on-chain trust layer: it holds sponsorship funds in escrow until a deliverable is verified and any dispute window closes, splits payments across collaborators atomically, and maintains a public registry proving which wallet belongs to which verified creator channel.

Three contracts, three responsibilities, one workspace:

| Contract | Crate | Responsibility |
|----------|-------|-----------------|
| Escrow | `contracts/escrow` | Sponsor→creator deals: fund, attest delivery, dispute window, release/resolve/refund |
| Payment Splitter | `contracts/splitter` | Per-creator collaborator split configs; atomic fan-out payouts |
| Creator Registry | `contracts/registry` | Public, verifier-writable channel ID ↔ Stellar wallet mapping |

## Architecture

```mermaid
graph TB
    subgraph Users
        SP[Sponsor / Brand]
        CR[Creator]
        COL[Collaborator]
        VER[Backend Verifier]
        ARB[Arbiter]
    end

    subgraph Contracts["Soroban Contracts (Rust)"]
        REG["contracts/registry\nCreatorRegistry"]
        ESC["contracts/escrow\nEscrow"]
        SPL["contracts/splitter\nPaymentSplitter"]
    end

    subgraph Shared
        COMMON["common\nbps math + test utils"]
    end

    subgraph Stellar["Stellar Network"]
        LEDGER[Ledger]
        TOKEN[USDC Token Contract]
    end

    CR -->|verified via OAuth off-chain| VER
    VER -->|register_creator| REG

    SP -->|fund deal| ESC
    ESC -->|lock funds| TOKEN
    VER -->|attest_delivery| ESC
    SP -.->|raise_dispute| ESC
    CR -.->|raise_dispute| ESC
    ESC -->|release: direct or via splitter| SPL
    SPL -->|distribute| TOKEN
    ARB -->|resolve_dispute / refund| ESC

    COL -->|configure_splits| SPL

    ESC -.uses.-> COMMON
    SPL -.uses.-> COMMON
    TOKEN --> LEDGER
```

### Escrow Lifecycle — Sequence Diagram

```mermaid
sequenceDiagram
    actor Sponsor
    actor Verifier as Backend Verifier
    actor Creator
    actor Arbiter
    participant Escrow
    participant Splitter as Payment Splitter
    participant Token as USDC Token

    Sponsor->>Escrow: fund(creator, arbiter, amount, deliverable_hash, window)
    Escrow->>Token: transfer(sponsor -> escrow)
    Escrow-->>Sponsor: deal_id

    Verifier->>Escrow: attest_delivery(deal_id)
    Note over Escrow: dispute window opens

    alt no dispute raised before window closes
        Sponsor->>Escrow: release(deal_id) [permissionless]
        alt splitter configured
            Escrow->>Splitter: approve + distribute(amount, creator)
            Splitter->>Token: fan-out to collaborators
        else no splitter
            Escrow->>Token: transfer(escrow -> creator)
        end
    else dispute raised within window
        Creator->>Escrow: raise_dispute(deal_id)
        Arbiter->>Escrow: resolve_dispute(deal_id, creator_bps)
        Escrow->>Token: split transfer (creator / sponsor)
    end
```

### Escrow Status State Machine

`Deal.status` is a single canonical `DealStatus` enum. The "dispute window" is modeled as a *time range* inside `DeliveryAttested` (from `delivery_attested_at` to `+ dispute_window_secs`), not a separate stored state:

```
┌─────────┐  attest_delivery  ┌───────────────────┐
│ Funded  │──────────────────▶│ DeliveryAttested   │
└─────────┘                   │ (dispute window)   │
                               └─────────┬──────────┘
                                         │
                        ┌────────────────┼────────────────┐
                        │ raise_dispute  │  release        │
                        ▼ (within window)│  (window closed)│
                  ┌───────────┐          ▼
                  │ Disputed  │    ┌───────────┐
                  └─────┬─────┘    │ Released  │
                        │          └───────────┘
          ┌─────────────┴─────────────┐
          │ resolve_dispute            │ refund
          ▼                            ▼
    ┌───────────┐               ┌───────────┐
    │ Resolved  │               │ Refunded  │
    └───────────┘               └───────────┘
```

## Contract Reference

### Escrow (`contracts/escrow`)

| Function | Auth | Status |
|----------|------|--------|
| `initialize(verifier)` | verifier | ✅ |
| `fund(sponsor, creator, arbiter, token, amount, deliverable_hash, dispute_window_secs, splitter) -> deal_id` | sponsor | ✅ |
| `attest_delivery(deal_id, verifier)` | verifier | ✅ |
| `raise_dispute(deal_id, caller)` | sponsor or creator | ✅ |
| `release(deal_id)` | permissionless (window-gated) | ✅ |
| `resolve_dispute(deal_id, arbiter, creator_bps)` | arbiter | ✅ |
| `refund(deal_id, arbiter)` | arbiter | ✅ |
| `get_deal(deal_id) -> Deal` | none (read) | ✅ |
| `set_verifier(current, new)` | current verifier | ✅ |
| `resolve_by_agreement(deal_id, sponsor, creator)` | — | ⏳ stub |

**Errors**: `NotInitialized`, `AlreadyInitialized`, `NotVerifier`, `NotArbiter`, `NotSponsorOrCreator`, `InvalidAmount`, `InvalidArbiter`, `DealNotFound`, `InvalidDealStatus`, `DisputeWindowActive`, `DisputeWindowClosed`, `InvalidSplitBps`, `Overflow`.

**Events**: `DealFunded`, `DeliveryAttested`, `DisputeRaised`, `DealReleased`, `DealResolved`, `DealRefunded`, `VerifierRotated`.

### Payment Splitter (`contracts/splitter`)

| Function | Auth | Status |
|----------|------|--------|
| `configure_splits(creator, shares)` | creator | ✅ |
| `distribute(depositor, token, creator, amount)` | permissionless (pulls via depositor's allowance) | ✅ |
| `get_split_config(creator) -> SplitConfig` | none (read) | ✅ |
| `remove_splits(creator)` | creator | ✅ |

Shares must be non-empty, contain no duplicate recipients, no zero-bps entries, at most `MAX_SPLIT_SHARES` (10) recipients, and sum to exactly 10,000 bps. `distribute` assigns integer-division dust to the last share so the full amount is always accounted for.

**Errors**: `InvalidSplitConfig`, `NoSplitConfigured`, `InvalidAmount`, `Overflow`.

**Events**: `SplitsConfigured`, `Distributed`, `SplitsRemoved`.

### Creator Registry (`contracts/registry`)

| Function | Auth | Status |
|----------|------|--------|
| `initialize(verifier)` | verifier | ✅ |
| `register_creator(verifier, channel_id, wallet, platform)` | verifier (upserts) | ✅ |
| `get_creator(channel_id) -> CreatorRecord` | none (public read) | ✅ |
| `is_verified(channel_id, wallet) -> bool` | none (public read) | ✅ |
| `set_verifier(current, new)` | current verifier | ✅ |

**Errors**: `NotInitialized`, `AlreadyInitialized`, `NotVerifier`, `ChannelNotFound`.

**Events**: `CreatorRegistered`, `VerifierRotated`.

## Security Notes

- **Role separation**: the backend's `verifier` (attests delivery) and a deal's `arbiter` (resolves disputes) are distinct addresses, enforced at `fund()` time (`InvalidArbiter` if they coincide) — a compromised verifier can't also decide dispute payouts.
- **Non-custodial funds routing**: money can only ever move to the creator (directly or via Splitter), back to the sponsor, or split between the two per arbiter resolution — never to an arbitrary address.
- **Atomic splits**: `distribute()` and `resolve_dispute()`'s payout happen within a single transaction.
- **Checked arithmetic**: all bps math goes through `common::bps_amount`, which returns `None` on overflow rather than panicking.
- Not yet done: adversarial test coverage (reentrancy patterns, dispute-timing boundary races, split fuzzing) and an external audit — required before mainnet funds exceed testnet scale.

## Workspace Layout

```
Cargo.toml                 # workspace root — resolver=2, shared release profile
common/                     # bps math + shared token test harness (no contract logic)
contracts/registry/         # CreatorRegistry — no inter-contract dependency
contracts/splitter/         # PaymentSplitter — depends on common
contracts/escrow/           # Escrow — depends on common + splitter (cross-contract release)
scripts/                    # deploy.sh, init_local_network.sh (placeholder shape)
.github/workflows/ci.yml    # fmt, clippy, test, build-wasm
docker-compose.yml          # local Stellar quickstart network
```

Each contract is its own crate because Soroban compiles one crate to one wasm binary, and these three are independently deployed. `common` stays deliberately thin — bps math and a token test-setup helper — since each contract has a genuinely distinct error/event surface.

## Quick Start

### Prerequisites

- Rust (stable) with the `wasm32v1-none` target — **not** `wasm32-unknown-unknown`: soroban-sdk 25.x's build script refuses that target on Rust 1.82+ (see [`rust-toolchain.toml`](rust-toolchain.toml)). `rustup` picks this up automatically from the pinned toolchain file.
- [`stellar-cli`](https://developers.stellar.org/docs/tools/developer-tools/cli/stellar-cli) for building/deploying wasm and managing local identities.
- Docker, for the local Stellar quickstart network.

### 1. Build

```bash
make build
# equivalent to: cargo build --target wasm32v1-none --release --workspace
```

### 2. Test

```bash
make test
# equivalent to: cargo test --workspace
```

### 3. Local network + deploy

```bash
docker compose up -d
./scripts/init_local_network.sh
DEPLOYER_IDENTITY=deployer VERIFIER_ADDRESS=<verifier-public-key> ./scripts/deploy.sh local
```

`deploy.sh` builds, optimizes, and deploys all three contracts, then calls `initialize` on Registry and Escrow immediately (set `VERIFIER_ADDRESS`) — deploy and init are kept in one script run so there's no window where an uninitialized contract sits on-chain for someone else to front-run. It does **not** yet persist addresses to a tracked config file — that wiring is part of the deferred 40%.

## Testing

```bash
cargo test --workspace
```

34 tests across the workspace, covering the happy path and the key authorization/validation failures for every implemented function — see the [Implementation Status](#implementation-status) table for what's covered vs. deferred. `common`'s `test_utils` module provides a shared Stellar Asset Contract test-token harness used by Escrow's and Splitter's tests.

## Linting & Formatting

```bash
make fmt-check   # cargo fmt --all -- --check
make clippy      # cargo clippy --workspace --all-targets -- -D warnings
```

Both are enforced in CI (`.github/workflows/ci.yml`).

## Known Toolchain Gotcha

`soroban-env-host`'s `Cargo.toml` pins `ed25519-dalek = ">=2.0.0"` (unbounded). A freshly-published `ed25519-dalek 3.0.0` is semver-incompatible with the `rand_chacha 0.3.1` version `soroban-env-host` was built against, which breaks `cargo test`/`cargo build` with the `testutils` feature on a fresh `Cargo.lock`. This repo's committed `Cargo.lock` pins `ed25519-dalek` back to `2.2.0`, which resolves it — **do not delete `Cargo.lock`** without re-verifying the build.

## License

MIT

## Support

- GitHub Issues: [Create an issue](https://github.com/CreatorPesa/Contracts/issues)
- Stellar Discord: https://discord.gg/stellar
- Stellar Developers: https://developers.stellar.org

## Contributing

Quick checklist before opening a PR:
- `cargo test --workspace` passes
- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` are clean
- New functions include tests and an entry in the relevant Contract Reference table above
- Changes to split/dispute-resolution logic get explicit review given the funds-movement implications

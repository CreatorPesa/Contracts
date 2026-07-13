.PHONY: build test fmt fmt-check clippy optimize deploy-local deploy-testnet clean

WASM_TARGET := wasm32v1-none
WASM_DIR := target/$(WASM_TARGET)/release
CONTRACTS := creatorpesa_escrow creatorpesa_splitter creatorpesa_registry

build:
	cargo build --target $(WASM_TARGET) --release --workspace

test:
	cargo test --workspace

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

# Runs stellar contract optimize over every built wasm, producing
# *.optimized.wasm alongside each. Requires stellar-cli.
optimize: build
	@for name in $(CONTRACTS); do \
		stellar contract optimize --wasm $(WASM_DIR)/$$name.wasm; \
	done

deploy-local: optimize
	./scripts/deploy.sh local

deploy-testnet: optimize
	./scripts/deploy.sh testnet

clean:
	cargo clean

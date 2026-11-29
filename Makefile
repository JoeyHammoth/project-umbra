WASM_BINDGEN_VERSION := 0.2.130

.PHONY: setup check fmt lint test licensing assets web web-test web-build web-budget web-browser

setup:
	rustup target add wasm32-unknown-unknown
	wasm-bindgen --version | grep -Fxq 'wasm-bindgen $(WASM_BINDGEN_VERSION)' || cargo install wasm-bindgen-cli --version $(WASM_BINDGEN_VERSION) --locked
	cd web && npm ci

check: fmt lint test licensing assets web

fmt:
	cargo fmt --all --check

lint:
	cargo clippy --workspace --all-targets -- -D warnings

test:
	cargo test --workspace

licensing:
	bash tools/check-licensing.sh

assets:
	bash tools/check-assets.sh

web:
	$(MAKE) web-test
	$(MAKE) web-build
	$(MAKE) web-budget
	$(MAKE) web-browser

web-test:
	cd web && npm test

web-build:
	cd web && npm run build

web-budget:
	cd web && npm run check:budget

web-browser:
	cd web && npm run check:browser

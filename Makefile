RUST_BIN := $(shell if command -v cargo >/dev/null 2>&1; then dirname $$(command -v cargo); elif [ -d /usr/lib/rust-1.97/bin ]; then echo /usr/lib/rust-1.97/bin; fi)
CARGO := $(if $(RUST_BIN),$(RUST_BIN)/cargo,cargo)
PATH := $(if $(RUST_BIN),$(RUST_BIN):$(PATH),$(PATH))

.PHONY: all core test run clean

all: core

core:
	PATH="$(PATH)" $(CARGO) build --release --manifest-path crates/linstitch-core/Cargo.toml

test:
	PATH="$(PATH)" $(CARGO) test --manifest-path crates/linstitch-core/Cargo.toml
	python3 -m py_compile app/linstitch/*.py

run: core
	PYTHONPATH=app python3 -m linstitch

clean:
	PATH="$(PATH)" $(CARGO) clean --manifest-path crates/linstitch-core/Cargo.toml
	rm -rf app/linstitch/__pycache__

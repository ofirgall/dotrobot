# make install     install `dots` into ~/.cargo/bin
# make run         open the TUI from this checkout (make run ARGS="status --all" runs any command)
# make run-web     open the web UI from this checkout (needs bun; make run-web WEB_ARGS="--no-open --port 7979")

ARGS ?= ui
WEB_ARGS ?=

.PHONY: install run run-web

install:
	cargo install --locked --path crates/dots-cli

run:
	cargo run --release -q -p dots-cli -- $(ARGS)

run-web:
	DOTS_WEB_REQUIRED=1 cargo run --release -q -p dots-cli -- web $(WEB_ARGS)

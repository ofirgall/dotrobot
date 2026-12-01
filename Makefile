# make install     install `dots` into ~/.cargo/bin
# make run         open the TUI from this checkout (make run ARGS="status --all" runs any command)

ARGS ?= ui

.PHONY: install run

install:
	cargo install --locked --path crates/dots-cli

run:
	cargo run --release -q -p dots-cli -- $(ARGS)

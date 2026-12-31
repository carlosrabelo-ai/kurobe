MAKEFLAGS += --no-print-directory

.DEFAULT_GOAL := help

.PHONY: build build-linux build-panel build-panel-linux build-panel-windows build-windows check clean deb fmt help install install-system lint quality run run-panel setup test uninstall uninstall-system

help: ## Show available targets
	@echo "kurobe - Available targets"
	@echo ""
	@grep -hE '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) \
		| sort \
		| awk 'BEGIN {FS = ":.*## "} {printf "  %-15s %s\n", $$1, $$2}'

setup: ## Fetch crate dependencies
	@../.make/setup.sh

build: ## Debug build into target/debug/
	@../.make/build.sh

build-linux: ## Release build for Linux into target/release/
	@../.make/build-linux.sh

build-windows: ## Release build for Windows into target/release/ (requires cross toolchain)
	@../.make/build-windows.sh

build-panel: ## Debug build of kurobe-panel (control panel + tray)
	@../.make/build-panel.sh

build-panel-linux: ## Release build of kurobe-panel for Linux
	@../.make/build-panel-linux.sh

build-panel-windows: ## Release build of kurobe-panel for Windows (requires cross toolchain)
	@../.make/build-panel-windows.sh

run: ## Run debug binary
	@../.make/run.sh $(ARGS)

run-panel: ## Run debug kurobe-panel binary
	@../.make/run-panel.sh $(ARGS)

test: ## Run cargo test
	@../.make/test.sh

check: ## Type-check with cargo check
	@../.make/check.sh

lint: ## Run clippy
	@../.make/lint.sh

fmt: ## Format with rustfmt
	@../.make/fmt.sh

quality: ## fmt + clippy + test
	@../.make/quality.sh

install: ## Install to ~/.local/bin (requires prior make build-linux)
	@../.make/install.sh

uninstall: ## Remove from ~/.local/bin (sudo only if needed)
	@../.make/uninstall.sh

deb: ## Build a .deb into dist/ (requires prior make build-linux)
	@../.make/deb.sh

install-system: ## Install to /usr/local/bin (requires prior make build-linux)
	@../.make/install-system.sh

uninstall-system: ## Remove from /usr/local/bin
	@../.make/uninstall-system.sh

clean: ## Remove target/ and dist/
	@../.make/clean.sh

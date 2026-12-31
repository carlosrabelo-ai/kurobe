MAKEFLAGS += --no-print-directory

.DEFAULT_GOAL := help

.PHONY: build build-linux build-panel build-panel-linux build-panel-windows build-windows check clean deb fmt help install install-system lint quality run run-panel setup test uninstall uninstall-system

help: ## Show available targets
	@$(MAKE) -C kurobe help

setup: ## Fetch crate dependencies
	@$(MAKE) -C kurobe setup

build: ## Debug build into target/debug/
	@$(MAKE) -C kurobe build

build-linux: ## Release build for Linux into target/release/
	@$(MAKE) -C kurobe build-linux

build-windows: ## Release build for Windows into target/release/ (requires cross toolchain)
	@$(MAKE) -C kurobe build-windows

build-panel: ## Debug build of kurobe-panel (control panel + tray)
	@$(MAKE) -C kurobe build-panel

build-panel-linux: ## Release build of kurobe-panel for Linux
	@$(MAKE) -C kurobe build-panel-linux

build-panel-windows: ## Release build of kurobe-panel for Windows (requires cross toolchain)
	@$(MAKE) -C kurobe build-panel-windows

run: ## Run debug binary
	@$(MAKE) -C kurobe run

run-panel: ## Run debug kurobe-panel binary
	@$(MAKE) -C kurobe run-panel

test: ## Run cargo test
	@$(MAKE) -C kurobe test

check: ## Type-check with cargo check
	@$(MAKE) -C kurobe check

lint: ## Run clippy
	@$(MAKE) -C kurobe lint

fmt: ## Format with rustfmt
	@$(MAKE) -C kurobe fmt

quality: ## fmt + clippy + test
	@$(MAKE) -C kurobe quality

install: ## Install to ~/.local/bin (requires prior make build-linux)
	@$(MAKE) -C kurobe install

uninstall: ## Remove from ~/.local/bin (sudo only if needed)
	@$(MAKE) -C kurobe uninstall

deb: ## Build a .deb into dist/ (requires prior make build-linux)
	@$(MAKE) -C kurobe deb

install-system: ## Install to /usr/local/bin (requires prior make build-linux)
	@$(MAKE) -C kurobe install-system

uninstall-system: ## Remove from /usr/local/bin
	@$(MAKE) -C kurobe uninstall-system

clean: ## Remove target/ and dist/
	@$(MAKE) -C kurobe clean

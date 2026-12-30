MAKEFLAGS += --no-print-directory

.DEFAULT_GOAL := help

.PHONY: build build-linux build-windows check help run setup test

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

run: ## Run debug binary
	@$(MAKE) -C kurobe run

test: ## Run cargo test
	@$(MAKE) -C kurobe test

check: ## Type-check with cargo check
	@$(MAKE) -C kurobe check

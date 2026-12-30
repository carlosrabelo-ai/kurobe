MAKEFLAGS += --no-print-directory

.DEFAULT_GOAL := help

.PHONY: build build-linux help setup

help: ## Show available targets
	@$(MAKE) -C kurobe help

setup: ## Fetch crate dependencies
	@$(MAKE) -C kurobe setup

build: ## Debug build into target/debug/
	@$(MAKE) -C kurobe build

build-linux: ## Release build for Linux into target/release/
	@$(MAKE) -C kurobe build-linux

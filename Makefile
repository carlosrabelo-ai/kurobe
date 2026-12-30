MAKEFLAGS += --no-print-directory

.DEFAULT_GOAL := help

.PHONY: help

help: ## Show available targets
	@$(MAKE) -C kurobe help

# Lock-In commands live in the justfile. This file only points at them.
.DEFAULT_GOAL := help
.PHONY: help FORCE

# An empty rule so the catch-all below does not try to rebuild this file.
Makefile: ;

help:
	@echo "Lock-In uses just. Run: just --list" >&2
	@exit 1

FORCE:

%: FORCE
	@echo "Lock-In uses just, not make." >&2
	@echo "    just $(MAKECMDGOALS)" >&2
	@echo "Knobs: just app build RELEASE=1" >&2
	@exit 1

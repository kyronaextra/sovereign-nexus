# Sovereign Nexus — one Makefile (RULESET V)
.PHONY: build test verify kit
build:
	cd imper-command && go build ./...
test:
	cd imper-command && go test ./...
verify:
	python toolkit/verify-deployed.py 0x2bb1788a19194932feda336520b6fe94a202b852
kit:
	cd toolkit && python deploy_v2.py --help 2>/dev/null || true

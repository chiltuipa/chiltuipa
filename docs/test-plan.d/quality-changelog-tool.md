order: 113
risk: A changelog fragment is malformed, is a symbolic link, prints a forged log line from its file name, leaves a bad file mode or temp file on failure, or is silently ignored when not ending in `.md`
test: `.github/scripts/tests/changelog-test.sh`: `check`, `notes`, `assemble` (order, permissions, failed `awk` cleanup), `pr` rule, non-`.md` and symbolic-link refusal, and newline file-name sanitising
where: `docs-check.yml`, job `changelog fragments`
state: exists; not a required check

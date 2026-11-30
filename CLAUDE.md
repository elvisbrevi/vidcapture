# Working on vidcapture

- Implement with the development skill: `.agents/skills/vidcapture-dev/SKILL.md`.
- Keep changes minimal (the "ponytail" approach): the smallest complete change, no unrequested options or abstractions.
- Every change ships through this flow, without asking again:
  1. Open a PR. Bump `version` in `Cargo.toml` when the change affects the published crate.
  2. Code-review the PR and fix the findings.
  3. Once CI is green, merge into `main` and delete the source branch.
  4. Publish the crate: run the `Release` workflow on `main` (workflow_dispatch). It publishes to crates.io and pushes the `v<version>` tag. CI does not publish on merge.
- Keep GitHub Actions within the free tier. The repo is public, so standard runners cost nothing, but don't add paid larger runners.

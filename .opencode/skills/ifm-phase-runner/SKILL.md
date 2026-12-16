---
name: IFM Phase Runner
description: Execute one ifm roadmap phase end-to-end with minimal context, mandatory safety checks, and a compact completion report
---

# IFM Phase Runner

Use this skill when the user asks to implement, continue, or verify a phase of the `ifm` project.

## Preconditions

1. Read the project root `AGENTS.md`.
2. Read only the relevant phase section of `docs/ROADMAP.md`.
3. Read only the relevant module section of `docs/ARCHITECTURE.md`, plus any specification section the phase touches.
4. Confirm the phase number and the exact scope before editing.

Do not load the whole `docs/` tree. Do not start the UI before the headless core, executor, rollback, and safety tests pass. Do not package before the UI and core pass the end-to-end checklist.

## Workflow

1. **State the boundary.** Name the phase, the modules being changed, and the safety rules affected.
2. **Plan the proof.** List the tests that will prove the change, including at least one failure-path test.
3. **Implement core first.** Keep business logic, persistence, and filesystem mutation in the headless core. The CLI and UI must call the core; they must not duplicate it.
4. **Protect the filesystem.** Analysis is read-only. Mutation requires an explicit `--execute` path, a committed journal row before the first change, and verification after execution. Never test against real user data.
5. **Run focused checks.** Use the Cargo workspace at the project root (`cargo` at `C:\Users\Windows 11 Pro\.cargo\bin\`). Run the smallest relevant `cargo test -p <crate> <filter>` selection first, then `cargo test --workspace` if the phase gate requires it. Run `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
6. **Update docs in the same change** if a command, schema, state name, category, tier, or config key changed.
7. **Stop at the phase gate.** Do not begin the next phase without the user's confirmation.

## Reporting

Return at most 6 bullets:

- Files changed (paths only).
- Tests run and pass/fail counts.
- Safety rules covered by new tests.
- Any assumption made.
- Any blocker or unresolved design question.

Do not paste large diffs or repeat code that is already in the conversation.

## Stop conditions

Stop and report instead of guessing when:

- A safety rule cannot be satisfied.
- A required adapter has unresolved dependencies, confidence below `0.60`, or any `blind_spots`.
- A path is a reparse point, cloud-only placeholder, locked, permission-denied, or inside a hard-blocked system location.
- The destination collides with different content, or free space is below the required size plus 10%.
- The journal cannot be written or committed.
- The requested change would require moving a file inside a detected project or resolved dependency target.

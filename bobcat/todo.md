# Bobcat IDE TODO

Planned work for the unified Bobcat IDE (native GUI + terminal, one binary).

## Done

- 0. Project setup
- 1. Terminal IDE (`bobcat-cli`)
- 2. Native GUI IDE (`bobcat-ide`)
- 3. Extraction and compatibility
- 4. Documentation and website

## Notes

- Keep both front ends thin: delegate language work to `lynxer` / `wynxer`.
- Prefer shared logic over duplicating editor behavior between GUI and terminal.
- Do not add a Lynxer/Wynxer web dependency.

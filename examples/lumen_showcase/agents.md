# AI Agent Instructions for `lumen_showcase`

This is a Sunrise content mod powered by **Project Lumen** (`served_by = "lumen"`).

## Rules
1. **Namespace ownership:** Every registered ID (`register_block`, `register_item`, `machine.declare`, `layout.declare`, `register_fluid`, `register_entity`, `worldgen.*`) MUST start with `lumen_showcase:` (for example `lumen_showcase:crusher`).
2. **Runtime language:** Sunrise loads `.luau`/`.lua` files under `data/lumen_showcase/lumen/` (`entry = "init.luau"`). NEVER place raw `.ts` or `.js` files inside `data/`.
3. **TypeScript workflow (if `ts/` exists):** Edit TypeScript in `ts/` against `./lumen.d.ts`, then run `lumen check` (transpiles `ts/*.ts` -> `data/lumen_showcase/lumen/*.luau` + type-checks + lints) and `lumen build` (outputs `target/lumen/lumen_showcase.smod`).
4. **Kid-safe sandbox caps:** No `os`, `io`, `debug`, `loadstring`; audio volume `0..=1`, particle count `<= 256`, explosion radius `<= 16`, storage/config `<= 1 MB`, 5 ms per-tick script budget.

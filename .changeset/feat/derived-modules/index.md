# feat/derived-modules changes

In commit order.

| Date             | Commit      | Change                                                                                                                | Introduced               |
| ---------------- | ----------- | --------------------------------------------------------------------------------------------------------------------- | ------------------------ |
| 2026-11-22 15:29 | `b37064bdf` | [chore(toolchain): take rustup from theedstow and drop setup-rust](2026-11-22-1529-theedstow-rustup.md)               |                          |
| 2026-12-12 22:14 | `482039f1a` | [fix(deno): update watched files without an event callback](2026-12-12-2214-watch-without-callback.md)                | `cfbe66610`              |
| 2026-12-12 22:16 | `912153e6b` | [fix(svelte): distinguish store member access from macro calls](2026-12-12-2216-store-completion.md)                  | `c729f98c7`              |
| 2026-12-12 22:23 | `abc842ff6` | [fix(vite): load configuration from the resolved project root](2026-12-12-2223-vite-root.md)                          | `c729f98c7`              |
| 2026-12-12 22:30 | `6d4d1799b` | [fix(core): retain generated imports used by declaration signatures](2026-12-12-2230-declaration-imports.md)          | `1cc2f3c4b`              |
| 2026-12-12 23:14 | `3edef0702` | [feat(expansion): expose interface and alias helpers through ES modules](2026-12-12-2314-derived-modules.md)          |                          |
| 2026-12-12 23:47 | `e250cc4a6` | [fix(endec): reject collection types with the wrong number of arguments](2026-12-12-2347-collection-arguments.md)     | `cfbe66610`              |
| 2026-12-13 00:10 | `5afe0b254` | [feat(config): support modules: 'none' for standalone helpers](2026-12-13-0010-standalone-helpers.md)                 |                          |
| 2026-12-13 00:23 | `22c663888` | [chore(release): bump every package to 0.7.0](2026-12-13-0023-version-0-7-0.md)                                       |                          |
| 2026-12-13 00:31 | `f03e31e17` | [docs(expansion): show how to emit and use derived modules](2026-12-13-0031-derived-module-docs.md)                   | `3edef0702`              |
| 2026-12-13 08:24 | `05376235e` | [fix(deps): clear RustSec advisories and yanked versions from both Cargo locks](2026-12-13-0824-rust-dependencies.md) | `48fc5def5`              |
| 2026-12-13 08:25 | `eb934a0e0` | [feat(verify): check each Cargo lockfile with cargo-deny before building](2026-12-13-0825-cargo-deny.md)              |                          |
| 2026-12-19 03:48 | `d0c5b0a09` | [fix(endec): reject forbidden host spaces in URL validation and decoding](2026-12-19-0348-url-host-spaces.md)         | `1cc2f3c4b`, `cfbe66610` |
| 2026-12-19 03:49 | `a03fba7f4` | [fix(deps): update wasmtime to 51.0.2 in both Cargo lockfiles](2026-12-19-0349-wasmtime-51-0-2.md)                    | `05376235e`              |
| 2026-12-21 01:49 | `de4201b44` | [fix(ci): give the restored home cache back to the container's root](2026-12-21-0149-ci-home-ownership.md)            | `379620155`, `eb934a0e0` |

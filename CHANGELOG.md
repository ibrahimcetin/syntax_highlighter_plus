# Changelog

## Unreleased

* Brought back the `github-dark` and `github-light` themes, alongside
  `github-dark-default` and `github-light-default`.

## 0.4.0

* **Breaking:** replaced the `github-dark` and `github-light` themes with
  `github-dark-default` and `github-light-default`, GitHub's current palette.
* Updated 28 grammars to `tm-grammars` 1.34.1.
* Added grammars: `dotenv`, `gdscript`, `glsl`, `groovy`, `hcl`, `latex`, `less`,
  `mermaid`, `nix`, `prisma`, `proto`, `solidity` and `terraform`. `latex` is no
  longer an alias of `tex`.
* Added aliases: `containerfile`, `env`, `gd`, `gradle`, `h`, `hpp`, `mmd`,
  `ndjson`, `protobuf`, `pyi`, `tf` and `tfvars`.
* Added the `html-derivative` grammar. HTML in Vue and Markdown now resolves
  through it.
* Tokenizing long blocks is 2-4x faster: regex matches are reused within a line.
* Less UI-thread work per highlight: tokens share their scope stacks instead of
  each carrying a copy. **Breaking:** `Token` is no longer exported; no public
  API used it.
* A line that exceeds the regex backtracking limit no longer panics and breaks
  highlighting until the app restarts.
* Aligned tokenizer edge cases with `vscode-textmate`. Most visibly, rules whose
  includes are all missing are dropped, so `a / b` in awk is no longer a regex.

## 0.3.2

* Fixed macOS release builds failing to load the native library ("mis-aligned
  LINKEDIT string pool"). rustc's symbol stripping on Apple targets produced a
  dylib that newer dyld rejects, so Cargo stripping is now disabled
  (`strip = false`); Flutter strips release dylibs itself on macOS/iOS.

## 0.3.1

* Fixed `flutter build` failing with "Failed to find lib.name in Cargo.toml"
  by declaring `[lib].name` explicitly in `rust/Cargo.toml` (`native_toolchain_rust`
  doesn't infer it from `[package].name` the way Cargo does).

## 0.3.0

* Migrated the native build backend from Cargokit to Dart/Flutter
  [native assets](https://cjycode.com/flutter_rust_bridge/manual/integrate/migrate-cargokit-to-native-assets)
  (`flutter_rust_bridge_hooks` + `hook/build.dart`). No more CocoaPods
  dependency on iOS/macOS, and the plugin no longer ships per-platform
  `android/`, `ios/`, `linux/`, `macos/`, `windows/` build glue.
* Bumped `flutter_rust_bridge` to 2.13.0.

## 0.2.0

* Bundled grammars are now zstd-compressed (`assets/grammars/*.json.zst`),
  decompressed on first use and cached for the process lifetime. Cuts the
  native library size roughly 4x with no measured tokenization overhead.
* Tuned the Rust release profile (LTO, single codegen unit, `opt-level = "s"`,
  stripped symbols) for a smaller binary at no measured perf cost.

## 0.1.0

* Replaced the C FFI Oniguruma binding with a Rust TextMate tokenization
  engine (the `onig` crate via `flutter_rust_bridge`). Tokenization now runs
  asynchronously off the UI thread.
* TextMate grammars are embedded into the native library at build time;
  embedded languages (e.g. code blocks inside markdown, JS inside HTML) are
  resolved across grammars.
* Added VS Code theme parsing with TextMate scope-selector matching
  (`SyntaxTheme`), including font styles (italic/bold/underline/strikethrough).
* `highlight()` returns a compact `TextSpan` tree; adjacent runs with equal
  styles are merged. An optional `style` parameter supplies the base
  `TextStyle`.
* Token offsets are UTF-16 code units, correct for emoji/CJK sources.

## 0.0.2

* Integrated Oniguruma as the underlying regular expression engine for improved parsing and compatibility with TextMate grammars.

## 0.0.1

* Initial release.

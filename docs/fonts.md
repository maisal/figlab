# Bundled font

M2 uses the static Regular face from
[googlefonts/Arimo at 4a6255f](https://github.com/googlefonts/Arimo/tree/4a6255f269916ae7ad3fc2706b0935e7621396b8).
Copyright 2026 The Arimo Project Authors. The [license](../web/public/fonts/OFL.txt)
is the SIL Open Font License 1.1. Keep it with the font in distributions.

We remove TrueType hinting and keep all Unicode characters and layout features.
This is the file measured in [S4](../experiments/s4-size/results/fonts.json)
as `Arimo-Regular-nohint.ttf` ([ADR 0013](adr/0013-wasm-size-and-startup.md)).
The native CLI embeds [the prepared file](../web/public/fonts/Arimo-Regular.ttf).
Vite copies that file and its license to `fonts/` under the app base URL.
The browser passes the same bytes to `TextShaper::from_arimo` in the render module.
The wasm binary does not embed another copy.

## Reproduce the file

Run these commands at the repository root with curl, shasum and uvx.
The commands write to `target/` and compare the result with the bundled files.

```sh
set -eu
base=https://raw.githubusercontent.com/googlefonts/Arimo/4a6255f269916ae7ad3fc2706b0935e7621396b8
mkdir -p target/arimo
curl -fsSL "$base/fonts/ttf/Arimo-Regular.ttf" -o target/arimo/original.ttf
curl -fsSL "$base/OFL.txt" -o target/arimo/OFL.txt
echo 'c46fda6859efb80c0a3c1faa868908a3d2fcb26eb7fd9602d73bebeec21bca3a  target/arimo/OFL.txt' | shasum -a 256 -c -
echo '41b22bc8f0b51f932825d37bc55b5eb6ba67dfe599a626e4aff2b43b624f9f8c  target/arimo/original.ttf' | shasum -a 256 -c -
uvx --from fonttools==4.66.1 pyftsubset target/arimo/original.ttf \
  '--unicodes=*' --no-hinting '--layout-features=*' '--name-IDs=*' \
  --output-file=target/arimo/Arimo-Regular.ttf
echo 'ad7dddc3a21b7521fc51a6b4292568712a86ed2a3272e63b9f02c4c521fd52da  target/arimo/Arimo-Regular.ttf' | shasum -a 256 -c -
cmp target/arimo/Arimo-Regular.ttf web/public/fonts/Arimo-Regular.ttf
cmp target/arimo/OFL.txt web/public/fonts/OFL.txt
```

The [font tests](../crates/figlab-render/src/text.rs) check the face name,
absence of variation and hinting tables, and absence of glyph instructions.

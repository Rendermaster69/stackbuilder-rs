# Vendored libraries

| File | Library | Version | License |
|---|---|---|---|
| `three.module.min.js` | three.js core (`build/three.module.js` + `three.core.js`, bundled + minified with esbuild) | r187 (npm `three@0.187.0`) | MIT, `LICENSE-three.txt` |
| `three-addons.min.js` | three.js addons we use (see `three-addons.entry.js`), bundled with `three` external | r187 | MIT, `LICENSE-three.txt` |
| `camera-controls.module.min.js` | camera-controls (smooth camera transitions) | 3.1.2 | MIT, `LICENSE-camera-controls.txt` |

Rebuild (from a temp folder, never inside the repo):

```sh
npm i three camera-controls esbuild
npx esbuild node_modules/three/build/three.module.js --bundle --format=esm --minify --legal-comments=none --outfile=three.module.min.js
npx esbuild three-addons.entry.js --bundle --format=esm --minify --external:three --legal-comments=none --outfile=three-addons.min.js
cp node_modules/camera-controls/dist/camera-controls.module.min.js .
```

`three-addons.entry.js` imports the addons with `./node_modules/three/examples/jsm/...` paths (esbuild treats `three/...` as external
when `three` is external).

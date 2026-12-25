#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
web/node_modules/.bin/esbuild --bundle --format=esm --minify --target=es2022 --legal-comments=inline \
  --outfile=site/vendor/three.min.js <<'JS'
export {
  ACESFilmicToneMapping, BackSide, Box3, BoxGeometry, CanvasTexture, DirectionalLight, EdgesGeometry, Group,
  LineBasicMaterial, LineSegments, Mesh, MeshBasicMaterial, MeshStandardMaterial, PerspectiveCamera,
  PlaneGeometry, PMREMGenerator, Scene, ShaderMaterial, Vector2, Vector3, WebGLRenderer,
} from "./web/node_modules/three/build/three.module.js";
export { GLTFLoader } from "./web/node_modules/three/examples/jsm/loaders/GLTFLoader.js";
export { MeshoptDecoder } from "./web/node_modules/three/examples/jsm/libs/meshopt_decoder.module.js";
JS

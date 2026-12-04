// The full build of the engine: also breaks Thai, Lao, Khmer and Burmese lines between words (their
// dictionaries, ~1.8 MB more than dist/mdcore.wasm). In a module of its own because bundlers (Vite,
// Rollup, webpack, esbuild) copy every `new URL('…', import.meta.url)` they see into the build: only
// hosts that import this file get the file.
//   import { fullWasmUrl } from 'markdown-engine-native/full'
//   const view = await createMarkdownView(el, { wasm: fullWasmUrl })
export const fullWasmUrl = new URL('../dist/mdcore-full.wasm', import.meta.url)

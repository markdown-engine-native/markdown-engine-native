/**
 * The full build of the engine (dist/mdcore-full.wasm): also breaks Thai, Lao, Khmer and Burmese lines
 * between words (~1.8 MB more). Pass it as `wasm` to loadCore / createMarkdownView. Only hosts that
 * import this module get the file in their build.
 */
export declare const fullWasmUrl: URL

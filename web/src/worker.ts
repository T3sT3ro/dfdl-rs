// Runs one request outside of the page's thread.
import { type Request, run } from './processor.ts';

self.onmessage = async (event: MessageEvent<{ module: WebAssembly.Module; request: Request }>) => {
  self.postMessage(await run(event.data.module, event.data.request));
};

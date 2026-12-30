# Web visualizer

[The visualizer](https://dashunderdash.com/dfdl-rs/) is a page that shows the schema, the infoset and the data side by side. Selecting an element highlights its bytes, and clicking a byte selects the element. It has the samples of all [formats](../formats), and opens your own files. The schema source can be edited, and the result follows. The processor runs in the browser as WebAssembly; nothing is uploaded.

CI publishes it after each merge. To run it locally, in this directory, you need Node 24 or later and [pnpm](https://pnpm.io):

```sh
rustup target add wasm32-unknown-unknown
pnpm install
pnpm dev      # then open http://localhost:5173
pnpm test
pnpm build    # writes a static page to dist
```

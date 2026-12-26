import { createWork } from "./pool.js";

const work = createWork();
let last = Promise.resolve();

onmessage = ({ data: { action, input } }) => {
  last = last.then(async () => {
    try {
      const output = await work[action](input);
      const buffers = Object.values(output ?? {}).map((value) => value?.buffer);
      postMessage({ output }, buffers.filter((buffer) => buffer instanceof ArrayBuffer));
    } catch (error) {
      postMessage({ error: error.message || String(error) });
    }
  });
};

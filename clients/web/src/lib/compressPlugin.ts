import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { promisify } from "node:util";
import { brotliCompress, constants } from "node:zlib";

import type { Plugin } from "vite";

const compress = promisify(brotliCompress);

const TEXT_ASSET = /^assets\/.+\.(?:js|css)$/;

export function compressPlugin(): Plugin {
  return {
    name: "mxr-compress",
    apply: "build",
    enforce: "post",
    async writeBundle(options, bundle) {
      const folder = options.dir;
      if (!folder) return;
      const files = Object.keys(bundle).filter((file) => TEXT_ASSET.test(file));
      await Promise.all(
        files.map(async (file) => {
          const path = join(folder, file);
          const source = await readFile(path);
          const small = await compress(source, {
            params: {
              [constants.BROTLI_PARAM_QUALITY]: constants.BROTLI_MAX_QUALITY,
              [constants.BROTLI_PARAM_SIZE_HINT]: source.byteLength,
            },
          });
          await writeFile(`${path}.br`, small);
        }),
      );
    },
  };
}

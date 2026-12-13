import { readFileSync } from 'node:fs';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig, type Plugin } from 'vite';

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8').trim();
const licenses = 'licenses.md';

/**
 * Vite lists the packages whose modules are bundled. The components adapted from
 * shadcn/ui and the styles of Tailwind also ship, without being such modules.
 */
function copiedLicenses(): Plugin {
  return {
    name: 'copied-licenses',
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        const file = bundle[licenses];
        if (file?.type !== 'asset') throw new Error('The licences are written before this step');
        const { version } = JSON.parse(read('node_modules/tailwindcss/package.json')) as { version: string };
        file.source += `\n## shadcn/ui (MIT)\n\n${read('src/components/ui/LICENSE')}\n`;
        file.source += `\n## tailwindcss - ${version} (MIT)\n\n${read('node_modules/tailwindcss/LICENSE')}\n`;
      },
    },
  };
}

export default defineConfig({
  plugins: [tailwindcss(), copiedLicenses()],
  build: { target: 'es2022', license: { fileName: licenses } },
});

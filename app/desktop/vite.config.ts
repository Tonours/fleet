import { readFileSync } from 'node:fs';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig, type Plugin } from 'vite';

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8').trim();
const licenses = 'licenses.md';

/**
 * Vite lists the packages whose modules are bundled. The components adapted from
 * shadcn/ui, the styles of Tailwind and the typeface also ship, without being such modules.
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
        file.source += `\n## Geist and Geist Mono (OFL-1.1)\n\n${read('src/fonts/OFL.txt')}\n`;
      },
    },
  };
}

/** The window loads and parses these files side by side, which one large file does not allow. */
const groups = [
  { name: 'react', test: /node_modules\/(react|react-dom|scheduler)\// },
  { name: 'components', test: /node_modules\/(@base-ui|@floating-ui|cmdk|@radix-ui|lucide-react|tailwind-merge)\// },
  { name: 'libraries', test: /node_modules\// },
];

export default defineConfig({
  plugins: [tailwindcss(), copiedLicenses()],
  build: {
    target: 'es2022',
    // Its `fetch` calls are refused by the CSP on Safari 16.4. The imports load the same files.
    modulePreload: { polyfill: false },
    license: { fileName: licenses },
    rolldownOptions: { output: { codeSplitting: { groups } } },
  },
});

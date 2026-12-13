import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [tailwindcss()],
  build: { target: 'es2022', license: { fileName: 'licenses.md' } },
});

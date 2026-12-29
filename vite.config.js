import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwind from '@tailwindcss/vite'
export default defineConfig({
  base: './',
  plugins: [react(), tailwind()],
  build: {
    rolldownOptions: {
      input: ['index.html', 'background.html'],
      output: {
        codeSplitting: {
          groups: [
            {
              name: 'locales',
              test: /[\\/]src[\\/]en\.json$/,
            },
            {
              name: 'react',
              test: /node_modules[\\/](react-dom|react|scheduler)[\\/]/,
            },
          ],
        },
      },
    },
  },
})

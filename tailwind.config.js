/** @type {import('tailwindcss').Config} */
export default {
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  darkMode: 'class',
  theme: {
    extend: {
      fontFamily: {
        mono: [
          'ui-monospace',
          'SFMono-Regular',
          'Menlo',
          'Monaco',
          'Consolas',
          '"Liberation Mono"',
          '"Courier New"',
          'monospace',
        ],
      },
      colors: {
        git: {
          bg: '#0d1117',
          panel: '#161b22',
          border: '#30363d',
          hover: '#21262d',
          text: '#c9d1d9',
          muted: '#8b949e',
          accent: '#58a6ff',
          added: '#238636',
          addedBg: 'rgba(46, 160, 67, 0.15)',
          deleted: '#da3633',
          deletedBg: 'rgba(248, 81, 73, 0.15)',
          modified: '#d29922',
          modifiedBg: 'rgba(210, 153, 34, 0.15)',
        },
      },
    },
  },
  plugins: [],
}

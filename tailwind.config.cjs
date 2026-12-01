/** @type {import('tailwindcss').Config} */
module.exports = {
  content: ['./ui/**/*.{html,js}'],
  theme: {
    extend: {
      colors: {
        canvas: 'var(--page)',
        surface: 'var(--surface)',
        ink: 'var(--text)',
        muted: 'var(--muted)',
        accent: 'var(--accent)',
      },
    },
  },
  plugins: [],
};

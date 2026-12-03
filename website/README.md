# FORGE Website & Documentation Hub

Static landing page and live documentation site for **FORGE**.

- Reads all markdown guides directly from `../docs/*.md`, `../RELEASE_NOTES.md`, and `../docs/assets/forge-workbench.png` (single source of truth).
- Outputs a static bundle into `website/dist/` ready for **GitHub Pages** or **Cloudflare Pages**.

## Local Development

```bash
cd website
npm install
npm run dev
```

## Production Build

```bash
cd website
npm run build
npm run preview
```

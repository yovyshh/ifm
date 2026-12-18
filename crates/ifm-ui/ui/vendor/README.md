# Vendored UI assets

This directory holds third-party assets embedded in the Tauri app bundle at
compile time. There is no npm package or frontend build step in this repo.

## GSAP 3.15.1

- File: `gsap.min.js` (core only; no plugins)
- Source: official npm package `gsap@3.15.1`, `dist/gsap.min.js`
- SHA-256: `3D1BEA374AB1B703CC5C4105358EEC63C4465EFDC573931DC116E34A0A190C1B`
- License: Standard "no charge" license, see `GSAP-LICENSE.txt` and
  https://gsap.com/standard-license

`ui/index.html` loads it before `app.js` with a plain
`<script src="vendor/gsap.min.js"></script>`, which satisfies the app's
`script-src 'self'` CSP.

### Updating

Run in a temporary directory outside the repo:

```powershell
npm pack gsap@<version>
tar -xzf gsap-<version>.tgz
Copy-Item package\dist\gsap.min.js <repo>\crates\ifm-ui\ui\vendor\gsap.min.js
```

Then update this README, `GSAP-LICENSE.txt`, and the expected version in the
UI tests.

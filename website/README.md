# CoreDir website

Static site (HTML, CSS, one small JavaScript file). No build step and no external requests.

## Files

- `index.html` — landing page, features, measured benchmarks, updates, install steps and download.
- `styles.css` — light and dark theme (`prefers-color-scheme`), responsive down to 360 px.
- `main.js` — reads `latest.json` and fills the download links, version, size, release date, release notes and SHA-256. The page works without it.
- `latest.json` — the update manifest used by the in-app updater (F12 → Updates) and by this site. Keys: `version`, `url`, `sha256`, `notes`, `published`, plus `size` in bytes for the page.
- `assets/icon.png`, `assets/favicon.png` — the CoreDir app icon converted from `apps/coredir/resources/coredir.ico`.
- `../vercel.json` — tells Vercel to serve `website/` as the output directory when the repository root is imported.

## Deploy on Vercel

1. Push the repository to GitHub (`main`).
2. Publish a GitHub release tagged `v<version>` that has these assets:
   - `CoreDirSetup-x64.exe` — the packed installer.
   - `latest.json` — the same manifest as `website/latest.json`, with the new version, URL, SHA-256 and notes.
3. In Vercel: **Add New → Project → Import** the repository. Framework preset: **Other**. Leave the build command empty. The root `vercel.json` sets the output directory to `website`, so no further settings are needed.
   - If you prefer to set the Root Directory to `website` in Vercel, that also works: the folder is a complete static site by itself.
4. Deploy. The download button uses `https://github.com/khanghbduong02/CoreDir/releases/latest/download/CoreDirSetup-x64.exe`, so keep the GitHub repository public for the button to work.

## Release checklist

For every new version:

1. Bump the version, build, pack `dist/CoreDirSetup-x64.exe`.
2. Compute `certutil -hashfile dist/CoreDirSetup-x64.exe SHA256`.
3. Update `website/latest.json` (`version`, `sha256`, `published`, `notes`, `size`).
4. Create the GitHub release and upload the installer plus the updated `latest.json`.
5. Commit and push; Vercel redeploys automatically.

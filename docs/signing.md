# Code signing (Phase 4B)

**Status: no signed build exists.** No code-signing certificate is installed on the build PC. The steps below are the release rule; an unsigned package must not be published as a release.

## Rule

A release package is publishable only when:

1. `CoreDirSetup-x64.exe`, `coredir.exe` and every helper exe carry a valid Authenticode signature from a trusted certificate.
2. `signtool verify /pa /all` succeeds for every exe.
3. `signtool verify /pa` on the installer succeeds after packing (the signature covers the stub; the appended payload is inside the signed file and must be verified again if the signature is added before packing).

If any check fails, the release build must fail (stop the release script, exit code 1) and must not upload anything.

## Steps (Windows SDK `signtool.exe`)

1. Install a certificate (EV or standard code-signing certificate) in the current user's certificate store, or use a cloud signing service with a hardware-backed key.
2. Sign every binary built by `cargo build --release --workspace`:

   ```powershell
   $ts = "http://timestamp.digicert.com"
   foreach ($f in "coredir.exe","coredir-contentd.exe","coredir-preview.exe","coredir-shell-host.exe","coredir-shell.exe","coredir-setup.exe") {
       signtool sign /fd SHA256 /tr $ts /td SHA256 /a "target\release\$f"
       if ($LASTEXITCODE -ne 0) { throw "sign failed: $f" }
   }
   ```

3. Pack `dist\CoreDirSetup-x64.exe` with the signed files (see `docs/installer.md`).
4. Verify:

   ```powershell
   signtool verify /pa /all dist\CoreDirSetup-x64.exe
   if ($LASTEXITCODE -ne 0) { throw "verify failed" }
   ```

5. If the stub itself is signed before packing, verify again after packing. If the appended payload breaks the signature, sign the packed installer as the last step instead.

## Not done

- No certificate, no signing run, no signed installer.
- The release build does not yet call the signing or verification step automatically; this document is the current gate for a manual release check.
- Timestamp server reachability was not tested on this PC.

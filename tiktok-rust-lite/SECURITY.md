# Security Policy

## Supported Versions

Security fixes are provided on the latest release line on `main` targeting **TikTok LIVE Studio 1.41.2** on Windows 10/11 x64.

| Version | Supported |
| --- | --- |
| 1.5.x | Yes |
| < 1.5.0 | No |

## Reporting a Vulnerability

Please **do not** open public GitHub issues for security vulnerabilities (such as IPC bypasses, session/cookie exposure, Authenticode verification bypasses, or Browser Source sandbox escapes).

Instead, report vulnerabilities privately via GitHub Security Advisories (**Security → Advisories → Report a vulnerability**) on this repository with:

1. Affected version / commit hash and Windows build.
2. Clear reproduction steps or proof-of-concept.
3. Expected security invariant vs. observed behavior.

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.

## Security Model Notes

- **Engine downloads**: Staged `.exe` and `.dll` binaries from TikTok's official CDN are verified against both in-archive MD5 (`md5.json`) and Windows Authenticode (`WinVerifyTrust` embedded + Windows Catalog) with a publisher allowlist before execution or staging commit.
- **IPC**: Named pipe IPC uses 16-byte CSPRNG pipe names, a 32-byte per-session handshake secret verified via constant-time comparison, and single-client lock-in per pipe.
- **Browser Source isolation**: Browser Source windows run in an isolated Electron partition (`persist:browser-sources`) with `contextIsolation: true`, `nodeIntegration: false`, `sandbox: true`, deny-all permissions, `http`/`https`-only navigation guards, and URL query/fragment redaction in debug logs. Note: the headless Electron host still passes `--no-sandbox` for Windows `highestAvailable` OOPIF compatibility on unelevated installs.

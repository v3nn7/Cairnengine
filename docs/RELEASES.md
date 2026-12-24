# Distribution and Hub updates

## Release inputs

The stable channel accepts a tag of the form `vX.Y.Z` that matches
`workspace.package.version`. Manual stable runs must select that same Git tag.
The default manual input is `nightly`. It uploads to a separate directory and
leaves both stable manifests untouched. A stable release must increase the
version already on R2. The old workflow's literal `nightly` value can be
replaced by the first stable release.

Configure the repository secrets `R2_ACCOUNT_ID`, `R2_ACCESS_KEY_ID`,
`R2_SECRET_ACCESS_KEY`, `R2_BUCKET_NAME` and `R2_PUBLIC_BASE_URL`. The latter
is the public HTTPS bucket root, for example `https://downloads.example.org`.
The publisher needs to list, read and write release objects. The public endpoint
must support GET and HEAD. Configure GitHub Pages to deploy from Actions and
allow `main` and stable release tags in the `github-pages` environment.

## Checks before publication

- The Windows release job calls `verify-windows.yml`. It runs the existing
  packager once, tests the CLI version, installs the NSIS package on the hosted
  runner, compares the expanded ZIP and installed files recursively, and checks
  uninstall. The ZIP and installer are retained as verified workflow artifacts.
- Linux unpacks and compares the tarball, checks executable permissions and
  runs the packaged CLI version check. Both platforms build the .NET 8 host.
  The archives must contain the CLI, Hub, Editor, Player, server, MCP, asset
  tool and the managed host DLL, runtime configuration and dependencies file.
  Running C# still requires the .NET 8 runtime on the target machine.
- The publisher downloads those artifacts from the same run and verifies the
  hashes reported by the build jobs. It uploads those bytes and `SHA256SUMS`,
  compares the R2 objects byte for byte and checks public availability. Only
  then can it advance `releases/latest.json`.

## Hub compatibility

R2 holds the stable release metadata. Pages copies the exact JSON to the URL
used by existing Hubs, `https://v3nn7.github.io/Cairnengine/latest.json`.
The release job also checks the copy against the generated SHA-256. Windows
and Linux Hubs receive their respective portable archives. The installer is
available separately via `windows_installer_url`. Hub checks on first opening
Updates and offers a manual refresh. It does not install updates automatically.

Keep the historical `docs/latest.json` unchanged. Before the first R2 manifest,
a documentation-only deploy can retain this snapshot only if it matches the
live Hub feed. A failed fetch, invalid manifest or digest mismatch stops the
Pages deploy and leaves the existing site in place. If R2 advanced and Pages
failed, rerun the Pages job after resolving the error. A new build is unnecessary.

## Offline tests

Run `python -B scripts/test_release_manifest.py -v` with Python 3.11 or newer.
It uses synthetic ZIP, tar and setup files under a unique directory in
`target/` and does not contact a bucket, run packaged programs or invoke Cargo.
The Rust test filters are `updater::tests` in `cairn-tools` and
`hub_updates_model::tests` in `cairn-hub`.

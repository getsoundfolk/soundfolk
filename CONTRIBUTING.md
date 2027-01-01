# Contributing to Soundfolk

Thanks for wanting to contribute! This repository contains the **public client** of Soundfolk, released under the
[Mozilla Public License 2.0](LICENSE) (`SPDX-License-Identifier: MPL-2.0`).

Everyone taking part, in issues, discussions and pull requests, follows the [code of conduct](CODE_OF_CONDUCT.md).

## License of your contributions

By submitting a contribution (pull request, patch…), you agree that:

1. it is distributed under the **MPL-2.0**, like the rest of the repository;
2. the project maintainer may **redistribute it under any other free license approved by the
   [OSI](https://opensource.org/licenses)** (for example GPL-2.0-or-later, alongside the MPL-2.0), **without
   asking for prior consent**. This right allows the project's license to evolve (e.g. adding a GPL option,
   required by some app stores) without contacting every contributor again.

If you do not agree with this second point, please do not contribute.

## Developer Certificate of Origin (DCO)

Every commit must be signed off (`git commit -s`), which adds a `Signed-off-by: Your Name <email>` line.
This certifies that you comply with the [Developer Certificate of Origin 1.1](https://developercertificate.org/):

> By making a contribution to this project, I certify that:
>
> (a) The contribution was created in whole or in part by me and I have the right to submit it under the open source
> license indicated in the file; or
>
> (b) The contribution is based upon previous work that, to the best of my knowledge, is covered under an appropriate
> open source license and I have the right under that license to submit that work with modifications, whether created
> in whole or in part by me, under the same open source license (unless I am permitted to submit under a different
> license), as indicated in the file; or
>
> (c) The contribution was provided directly to me by some other person who certified (a), (b) or (c) and I have not
> modified it.
>
> (d) I understand and agree that this project and the contribution are public and that a record of the contribution
> (including all personal information I submit with it, including my sign-off) is maintained indefinitely and may be
> redistributed consistent with this project or the open source license(s) involved.

### Automatic check

A GitHub Action ([`dco.yml`](.github/workflows/dco.yml)) runs on every pull request and fails if a commit has no
`Signed-off-by` line, or if the email in that line differs from the commit author's email. Merge commits and bot
commits are ignored. To sign off commits you already made on your branch:

```bash
git rebase --signoff main
git push --force-with-lease
```

### Local check

A `commit-msg` hook ([`.githooks/commit-msg`](.githooks/commit-msg)) applies the same rule when you commit, before
anything reaches GitHub. Enable it once per clone:

```bash
git config core.hooksPath .githooks
```

## AI-generated content

You remain responsible for what you submit: review it, understand it, and do not submit code whose origin you
cannot certify as above.

## Trademark

The **Soundfolk** name and logo are **not** covered by this repository's license: a fork must use a different
name.

## Before opening a pull request

The CI ([`ci.yml`](.github/workflows/ci.yml)) runs these on every pull request; run them first:

```bash
cd src-tauri
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cd ..
npm run format
npm run lint
npm run check
npm test
```

`npm run lint` runs ESLint, then Stylelint on the CSS (`npm run lint:css`): colors and durations through
tokens, radii, weights and sizes on their scales, a reduced-motion fallback for every transition or
animation, a stable scrollbar gutter on scrolling panels ([docs/07-visual-design.md](docs/07-visual-design.md)).
The last two come from a local plugin, `stylelint-plugin-soundfolk.js`. A rule broken on purpose says
why: `/* stylelint-disable-next-line rule -- why */`. Last, [knip](https://knip.dev) (`knip.json`) finds
files, exports and npm packages nothing uses; the exports of the generated `src/lib/bindings.ts` are
left out. Then `.github/scripts/check-unused-bindings.sh` lists the Tauri commands the front end never
calls and the events it never listens to, which neither Rust nor knip sees.

`src/lib/bindings.ts` (the commands and the types they carry) is generated from the Rust code: a test
fails when it is out of date, and writes it again, so after changing a command or one of its types run
`cargo test bindings` in `src-tauri` and commit the new file.

The experimental app drawn by Blitz ([`src-blitz`](src-blitz), see
[docs/02-architecture.md](docs/02-architecture.md)) is a Cargo workspace of its own, which the commands above do
not reach. After a change in it, in the core's public API or in the styles it takes from `src/`, run:

```bash
cd src-blitz
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

It needs `libasound2-dev` and `libfontconfig1-dev` on Debian and Ubuntu, and `cargo run --release` starts it. Its CI
job never fails the run: a red one still asks to be looked at.

New source files start with `SPDX-License-Identifier: MPL-2.0` (as a comment);
`.github/scripts/check-spdx.sh` checks it.

The CI also runs [typos](https://github.com/crate-ci/typos) (spelling, rules in `_typos.toml`),
[cargo-machete](https://github.com/bnjbvr/cargo-machete) (unused crates), and
[actionlint](https://github.com/rhysd/actionlint) and [zizmor](https://docs.zizmor.sh) (workflows).
Dependencies (advisories, licenses, duplicates) are checked by [`deps.yml`](.github/workflows/deps.yml), with
[cargo-deny](https://github.com/EmbarkStudios/cargo-deny) (`cd src-tauri && cargo deny check`).
When no hosted runner picks up a CI or Release job (it happens on macOS),
[`ci-retry.yml`](.github/workflows/ci-retry.yml) re-runs it, at most three times, waiting longer before each
(20 minutes, 1 hour, 2 hours). A job that ran and failed is never re-run on its own, nor
a run that a newer one of the same workflow and branch replaced. To see what it would do on a past run:
`.github/scripts/ci-retry.sh getsoundfolk/soundfolk RUN_ID 1 --dry-run`.
Within a Release run, the steps that publish (the GitHub release, the APT repository, winget, the site) try
again after a server error, 1 then 5 minutes later ([`retry.sh`](.github/scripts/retry.sh)). The nightly is
uploaded to a draft before it replaces the previous one
([`publish-nightly.sh`](.github/scripts/publish-nightly.sh)): a failed upload leaves the previous nightly online.

### Pre-commit hook

A `pre-commit` hook ([`.githooks/pre-commit`](.githooks/pre-commit)) runs the fast checks on the files a commit
touches: `cargo fmt`, Prettier, typos (when installed) and the SPDX lines. It comes with the `commit-msg` hook
(`git config core.hooksPath .githooks`, see above). Skip it once with `git commit --no-verify`.

### Formatting commits and `git blame`

The commits that only reformat code are listed in `.git-blame-ignore-revs`. To have `git blame` skip them:

```bash
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

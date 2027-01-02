# 📦 RPM repository

How an `.rpm` installed once keeps itself up to date on Fedora and openSUSE: Soundfolk's own repository, which
`dnf`, `zypper` and the software centres read like any other. The APT repository ([17](17-apt-repository.md)), for
RPM: same key, same rules. This page says what differs.

**Status: set up on 2027-01-02 (§5), empty until the first release that ships the subscribing package.** That release
must follow at once the merge of this code: a nightly built in between would subscribe systems to an empty repository.

## 1. What the listener sees
* **They install the `.rpm` once.** The package subscribes the system: new versions come with its other updates. The
  first time, the system asks whether to trust Soundfolk's key.
* **The update notice says so**, as for the `.deb` (Settings › About).
* **They can leave.** Deleting `soundfolk.repo` (in `/etc/yum.repos.d/` on Fedora, `/etc/zypp/repos.d/` on openSUSE)
  stops the updates; later upgrades do not put it back. Removing the package removes it too, and installing the
  package again subscribes again.
* **Or subscribe first** (§4): the package is then checked from the first install.

## 2. The repository
* Served by GitHub Pages from the `main` branch of `getsoundfolk/rpm`, at `https://getsoundfolk.github.io/rpm`.
* x86_64 only. One package serves Fedora and openSUSE: it asks for libraries, not for package names (16 §7.3).
* Tagged releases only, never a nightly. The last three versions stay.
* Each package is signed, and so is the list of packages (`repomd.xml.asc`): the source asks for both (`gpgcheck`,
  `repo_gpgcheck`).
* The `.rpm` attached to the GitHub release is **not** signed: the key lives in the last job only. It is the same
  package, and its attestation vouches for it; the repository's copy differs from it by its signature.

## 3. How it is built
* `release.yml`, job **Update the RPM repository**, after the release is published, independent of the APT job. It
  runs `.github/scripts/update-rpm-repo.sh` and pushes one commit without history to `getsoundfolk/rpm`.
* The script signs the new package, checks it against the public key, drops the oldest versions, and rebuilds and
  signs `repodata/`.
* It runs in the protected `apt` environment, where the signing key already is, and refuses to sign with a key that
  is not the one in `src-tauri/packaging/rpm/soundfolk-archive-key.asc`.
* The package side is in `src-tauri/packaging/rpm/`: the source file and the key (installed under
  `/usr/share/soundfolk/rpm/`), `postinst.sh` that copies the source once, and `postrm.sh` that removes it with the
  package.

## 4. Subscribing without the `.rpm`
```bash
# Fedora
sudo curl -fsSLo /etc/yum.repos.d/soundfolk.repo https://getsoundfolk.github.io/rpm/soundfolk.repo
sudo dnf install soundfolk
# openSUSE
sudo zypper addrepo https://getsoundfolk.github.io/rpm/soundfolk.repo
sudo zypper install soundfolk
```
The package leaves this source alone, on install and on removal.

## 5. Keys and setup
The signing key is the APT repository's (17 §5): `APT_SIGNING_KEY`, already in the environment `apt`.
`soundfolk-archive-key.asc` is the same public key as `soundfolk-archive-keyring.gpg`, in the format RPM reads. When
the key changes, export it again and commit both:
```bash
GNUPGHOME=$(mktemp -d) sh -c 'gpg --import src-tauri/packaging/apt/soundfolk-archive-keyring.gpg &&
  gpg --armor --export > src-tauri/packaging/rpm/soundfolk-archive-key.asc'
```

**Setting up the repository**, once, by a maintainer, before the first release that subscribes:
```bash
gh repo create getsoundfolk/rpm --public --add-readme --description "Soundfolk's RPM repository"
gh api -X POST repos/getsoundfolk/rpm/pages -f 'source[branch]=main' -f 'source[path]=/'
keys=$(mktemp -d)
ssh-keygen -t ed25519 -N '' -C 'soundfolk release' -f "$keys/rpm-deploy"
gh repo deploy-key add "$keys/rpm-deploy.pub" --repo getsoundfolk/rpm --title 'soundfolk release' --allow-write
gh secret set RPM_DEPLOY_KEY --env apt --repo getsoundfolk/soundfolk < "$keys/rpm-deploy"
rm -rf "$keys"
```
Until `RPM_DEPLOY_KEY` exists, the job says so and stops without an error.

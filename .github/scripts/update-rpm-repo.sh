#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
#
# Adds an .rpm to Soundfolk's RPM repository, signed, and signs the repository again
# (docs/20-rpm-repository.md). The repository is a folder served as is (GitHub Pages):
#
#   packages/Soundfolk-<version>-1.x86_64.rpm   the last KEEP versions, signed with SIGNING_KEY
#   repodata/                                   repomd.xml is signed too (repomd.xml.asc)
#   soundfolk-archive-key.asc, soundfolk.repo   the public key and the source, for a manual setup
#
# repodata/ is rebuilt from packages/: nothing else is kept between runs.
#
# Usage: update-rpm-repo.sh <repository folder> <package.rpm> <folder of the key and soundfolk.repo>
# Environment: SIGNING_KEY, the fingerprint of a secret key in GnuPG's keyring;
#              KEEP, how many versions stay (default 3).
# Needs rpm, rpmsign and createrepo_c (Debian: rpm, createrepo-c).
set -euo pipefail

repo=$1
rpm=$2
packaging=$3
: "${SIGNING_KEY:?the fingerprint of the signing key}"
keep=${KEEP:-3}

package=$(rpm -qp --nosignature --queryformat '%{NAME}' "$rpm")
if [ "$package" != soundfolk ]; then
  echo "$rpm: package $package, not soundfolk" >&2
  exit 1
fi

mkdir -p "$repo/packages"
added="$repo/packages/${rpm##*/}"
cp "$rpm" "$added"
# The path of gpg is given: Debian's rpm is built without one.
rpmsign --define "__gpg $(command -v gpg)" --define "_gpg_name $SIGNING_KEY" --addsign "$added"

# rpmsign may succeed without a signature that the public key verifies: checked against that key
# alone, in an RPM database of its own.
keys=$(mktemp -d)
trap 'rm -rf "$keys"' EXIT
rpmkeys --dbpath "$keys" --import "$packaging/soundfolk-archive-key.asc"
rpmkeys --dbpath "$keys" --define '_pkgverify_level signature' --checksig "$added"

# The oldest versions leave.
mapfile -t packages < <(
  for file in "$repo"/packages/*.rpm; do
    printf '%s\t%s\n' "$(rpm -qp --nosignature --queryformat '%{VERSION}' "$file")" "$file"
  done | sort -t $'\t' -k1,1 -V | cut -f2
)
for ((i = 0; i < ${#packages[@]} - keep; i++)); do
  echo "dropping ${packages[i]##*/}"
  rm -f "${packages[i]}"
done

rm -rf "$repo/repodata"
# gzip: every dnf and zypper reads it.
createrepo_c --quiet --no-database --general-compress-type=gz "$repo"
gpg --batch --yes --local-user "$SIGNING_KEY" --armor --detach-sign \
  --output "$repo/repodata/repomd.xml.asc" "$repo/repodata/repomd.xml"

cp "$packaging/soundfolk-archive-key.asc" "$repo/"
# For who subscribes before installing: the key comes from the repository, not from the package,
# and the package leaves this file alone.
sed -e '/^#/d' -e 's|^gpgkey=.*|gpgkey=https://getsoundfolk.github.io/rpm/soundfolk-archive-key.asc|' \
  "$packaging/soundfolk.repo" > "$repo/soundfolk.repo"
# Served as is: no Jekyll build on GitHub Pages.
touch "$repo/.nojekyll"

echo "repository: $(ls "$repo/packages")"

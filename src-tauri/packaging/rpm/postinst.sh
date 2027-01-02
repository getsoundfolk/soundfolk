#!/bin/sh
# SPDX-License-Identifier: MPL-2.0
#
# After the soundfolk package is installed or upgraded: subscribes the system to Soundfolk's RPM
# repository (docs/20-rpm-repository.md), so that the system's updates install new versions. Done
# once: a listener who deletes the file is not subscribed again, and a system that already lists
# the repository elsewhere keeps its own entry.
set -e

TEMPLATE=/usr/share/soundfolk/rpm/soundfolk.repo
ADDED=/var/lib/soundfolk/rpm-repo-added

if [ ! -e "$ADDED" ]; then
  # openSUSE first: it may have /etc/yum.repos.d too, which zypper does not read.
  for folder in /etc/zypp/repos.d /etc/yum.repos.d; do
    if [ -d "$folder" ]; then
      if [ ! -e "$folder/soundfolk.repo" ] && ! grep -rqs 'getsoundfolk.github.io/rpm' "$folder"; then
        install -m 644 "$TEMPLATE" "$folder/soundfolk.repo"
      fi
      mkdir -p "${ADDED%/*}"
      touch "$ADDED"
      break
    fi
  done
fi

exit 0

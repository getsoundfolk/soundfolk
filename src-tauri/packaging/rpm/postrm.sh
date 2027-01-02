#!/bin/sh
# SPDX-License-Identifier: MPL-2.0
#
# After the soundfolk package is removed: its repository goes with it, since the key it is
# checked with was part of the package. Installing the package again subscribes again (postinst.sh).
set -e

# How many versions are left: 1 during an upgrade, 0 once the package is removed.
if [ "$1" = 0 ]; then
  for folder in /etc/zypp/repos.d /etc/yum.repos.d; do
    # Only the file the package wrote: one a listener rewrote by hand is theirs.
    if grep -qs 'Added by the soundfolk package' "$folder/soundfolk.repo"; then
      rm -f "$folder/soundfolk.repo"
    fi
  done
  rm -rf /var/lib/soundfolk
  # RPM removes the package's files, not the folders it made for them.
  rmdir /usr/share/soundfolk/rpm /usr/share/soundfolk 2> /dev/null || true
fi

exit 0

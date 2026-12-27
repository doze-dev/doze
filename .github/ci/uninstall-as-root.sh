#!/usr/bin/env bash
# `doze uninstall` for real, as root, on a whole Linux machine (crates/doze-cli/tests/uninstall_as_root.rs): in a container of
# its own with systemd as its first process, made for this and removed after. Nothing of the machine around it is touched.
# The disks of uninstall_disks.rs, and those of doze-os, are mounted there too, as only root may. CI's `check` runs it on its
# own runner; by hand it needs docker (or DOCKER=podman) that may start a privileged container.
set -euo pipefail
docker=${DOCKER:-docker}
work=$(mktemp -d)
box=
end() {
  [ -z "$box" ] || "$docker" rm -f -v "$box" > /dev/null || true
  rm -rf "$work"
}
trap end EXIT

cargo build -p doze-cli --bin doze
target=${CARGO_TARGET_DIR:-target}
cp "$target/debug/doze" "$work/doze"
# The program of one test; cargo names doze's own beside it.
program() {
  local at
  at=$(cargo test "$@" --no-run --message-format=json |
    sed -n '/"overflow_checks":[a-z]*,"test":true/s/.*"executable":"\([^"]*\)".*/\1/p' | tail -1)
  [ -x "$at" ] || { echo "no test program for $*" >&2; exit 1; }
  echo "$at"
}
cp "$(program -p doze-cli --test uninstall_as_root)" "$work/as-root"
cp "$(program -p doze-cli --test uninstall_disks)" "$work/disks"
cp "$(program -p doze-os --lib)" "$work/os"

"$docker" build -q -t doze-uninstall-as-root - <<'D'
FROM ubuntu:24.04
RUN apt-get update && apt-get install -y --no-install-recommends \
    systemd systemd-resolved dbus sudo ca-certificates openssl procps iproute2 && rm -rf /var/lib/apt/lists/*
RUN useradd -m -d /home/e2e e2e && echo 'e2e ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/e2e
CMD ["/usr/lib/systemd/systemd"]
D
box=$("$docker" run -d --privileged --tmpfs /run --tmpfs /run/lock -v "$work:/e2e:ro" doze-uninstall-as-root)
# Its bus comes first, then its services; "degraded" is well enough.
for _ in $(seq 60); do
  state=$("$docker" exec "$box" systemctl is-system-running --wait 2> /dev/null || true)
  case $state in running | degraded) break ;; esac
  sleep 1
done
echo "the machine is ${state:-not there}"
# As on a real machine: look-ups go to systemd-resolved, and the list of certificates is as the system's own tool writes it.
"$docker" exec "$box" sh -ec '
  umount /etc/resolv.conf
  ln -sf /run/systemd/resolve/stub-resolv.conf /etc/resolv.conf
  update-ca-certificates'
"$docker" exec "$box" install -D -o e2e -g e2e -m 0755 /e2e/doze /home/e2e/.local/bin/doze
"$docker" exec "$box" sh -ec '
  chown -R e2e:e2e /home/e2e
  DOZE_UNINSTALL_AS_ROOT_UID=$(id -u e2e) /e2e/as-root --nocapture --test-threads=1
  export DOZE_TEST_MOUNTS=1
  /e2e/os a_folder_with_a_disk_in_it_is_not_emptied
  /e2e/disks --test-threads=1'

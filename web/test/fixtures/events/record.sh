#!/bin/bash
# Re-record the NDJSON fixtures in this directory from the real `dots` binary.
# Usage: web/test/fixtures/events/record.sh   (needs `cargo build -p dots-cli` first)
# Each run happens in a throwaway sandbox: script-provider packages with harmless commands,
# --home and --machine-config in a temp dir, a minimal environment, and the fake sudo scripts
# from crates/dots-testkit. Nothing touches the real home, package managers or sudo.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../.." && pwd)
dots=${DOTS_BIN:-$repo/target/debug/dots}
kit=$repo/crates/dots-testkit/fixtures
[ -x "$dots" ] || { echo "build first: cargo build -p dots-cli" >&2; exit 1; }

# sandbox <dir> <name>|<package.toml extras>|<install command> ...
sandbox() {
  local tmp=$1; shift
  mkdir -p "$tmp/repo" "$tmp/home" "$tmp/sentinel"
  printf 'schema = 1\nname = "t"\n' > "$tmp/repo/dots.toml"
  local names="" spec name extra install
  for spec in "$@"; do
    IFS='|' read -r name extra install <<<"$spec"
    mkdir -p "$tmp/repo/packages/$name"
    printf 'schema = 1\nname = "%s"\n%s\n[providers.script]\ncheck = "test -f $HOME/%s.installed"\nversion = "echo 1.0.0"\ninstall = "%s"\n' \
      "$name" "$extra" "$name" "$install" > "$tmp/repo/packages/$name/package.toml"
    names="$names\"$name\", "
  done
  mkdir -p "$tmp/repo/bundles"
  printf 'schema = 1\npackages = [%s]\n' "${names%, }" > "$tmp/repo/bundles/all.toml"
  printf 'schema = 1\nroot = "%s"\nbundles = ["all"]\n' "$tmp/repo" > "$tmp/machine.toml"
}

# dots_in <dir> [VAR=value ...] -- <dots args>   (stdout only; stdin closed)
dots_in() {
  local tmp=$1; shift
  local envs=()
  while [ "$1" != "--" ]; do envs+=("$1"); shift; done; shift
  (cd "$tmp" && env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin HOME="$tmp/sentinel" DOTS_PROVIDERS=script \
    ${envs[@]+"${envs[@]}"} "$dots" --home "$tmp/home" --machine-config "$tmp/machine.toml" "$@" </dev/null 2>/dev/null) || true
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# 1. dry run
sandbox "$work/a" 'alpha||touch $HOME/alpha.installed' 'beta||touch $HOME/beta.installed'
dots_in "$work/a" -- apply --dry-run --events > "$here/apply-dry-run.ndjson"

# 2. success: three packages, output lines
sandbox "$work/b" 'alpha||echo hi-alpha; echo second-alpha; touch $HOME/alpha.installed' \
  'beta||echo hi-beta; touch $HOME/beta.installed' 'gamma||echo hi-gamma; touch $HOME/gamma.installed'
dots_in "$work/b" -- apply --events --yes > "$here/apply-success.ndjson"

# 3. a failing install
sandbox "$work/c" 'good||echo fine; touch $HOME/good.installed' 'bad||echo about to fail; echo boom >&2; exit 1'
dots_in "$work/c" -- apply --events --yes > "$here/apply-failed.ndjson"

# 4. interrupted: SIGINT to the dots process once the slow install has started
sandbox "$work/d" 'slow||touch $HOME/marker; sleep 5; touch $HOME/slow.installed'
set -m  # job control, so the background job does not start with SIGINT ignored
(cd "$work/d" && exec env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin HOME="$work/d/sentinel" DOTS_PROVIDERS=script \
  "$dots" --home "$work/d/home" --machine-config "$work/d/machine.toml" apply --events --yes \
  </dev/null 2>/dev/null > "$here/apply-interrupted.ndjson") &
pid=$!
for _ in $(seq 1 1000); do [ -e "$work/d/home/marker" ] && break; sleep 0.02; done
[ -e "$work/d/home/marker" ] || { echo "slow install never started" >&2; exit 1; }
sleep 0.2
kill -INT "$pid"
wait "$pid" || true
set +m

# 5. sudo steps left alone (plain apply)
sudo_pkgs=('fd|requires_sudo = true|touch $HOME/fd.installed' 'bat||touch $HOME/bat.installed')
sandbox "$work/e" "${sudo_pkgs[@]}"
dots_in "$work/e" -- apply --events --yes > "$here/apply-sudo-not-requested.ndjson"

# 6. cached sudo credential
sandbox "$work/f" "${sudo_pkgs[@]}"
dots_in "$work/f" DOTS_TEST_SUDO="$kit/fake-sudo-cached" -- apply --with-sudo --events --yes > "$here/apply-sudo-cached.ndjson"

# 7. askpass dialog accepted, then declined
printf '#!/bin/sh\nprintf "%%s\\n" "$DOTS_FAKE_SUDO_PASSWORD"\n' > "$work/askpass-ok"
printf '#!/bin/sh\nexit 1\n' > "$work/askpass-no"
chmod +x "$work/askpass-ok" "$work/askpass-no"
sandbox "$work/g" "${sudo_pkgs[@]}"
dots_in "$work/g" DOTS_TEST_SUDO="$kit/fake-sudo-askpass" DOTS_FAKE_SUDO_PASSWORD=canary-pw \
  DOTS_FAKE_SUDO_STAMP="$work/g.stamp" SUDO_ASKPASS="$work/askpass-ok" -- apply --with-sudo --events --yes > "$here/apply-sudo-askpass.ndjson"
sandbox "$work/h" "${sudo_pkgs[@]}"
dots_in "$work/h" DOTS_TEST_SUDO="$kit/fake-sudo-askpass" DOTS_FAKE_SUDO_PASSWORD=canary-pw \
  DOTS_FAKE_SUDO_STAMP="$work/h.stamp" SUDO_ASKPASS="$work/askpass-no" -- apply --with-sudo --events --yes > "$here/apply-sudo-declined.ndjson"

grep -l canary-pw "$here"/*.ndjson && { echo "password leaked into a fixture" >&2; exit 1; }
wc -l "$here"/*.ndjson

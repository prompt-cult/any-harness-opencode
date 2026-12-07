#!/bin/sh
# Verify the any-harness-opencode launcher (bin/any-harness-opencode):
# missing/empty key handling, environment-only key loading, and secret hygiene,
# exercised against a fake repo root. POSIX sh only.

set -eu

# Repo root: tests/scripts -> up three levels.
repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
scratch="$repo_root/.tmp/launcher-test"
proxy_bin=${PROXY_BIN:-$repo_root/target/debug/any-harness-opencode}

if [ ! -x "$proxy_bin" ]; then
    echo "test_launcher: PROXY_BIN not found or not executable: $proxy_bin" >&2
    exit 2
fi

fake_key="sk-test-launcher-fake"

# --- fake repo root with the launcher and a symlinked binary ---
rm -rf "$scratch"
fake_root="$scratch/fakeroot"
mkdir -p "$fake_root/bin" "$fake_root/target/release"
cp "$repo_root/bin/any-harness-opencode" \
    "$fake_root/bin/any-harness-opencode"
ln -s "$proxy_bin" "$fake_root/target/release/any-harness-opencode"

launcher="$fake_root/bin/any-harness-opencode"

failures=0

# run_case NAME EXPECT_RC EXPECTED_ERR_FRAGMENT -- ARGS...
# Runs the launcher with the key mode selected by $key_mode and records
# stdout/stderr under $scratch. Missing/empty key cases must exit nonzero with
# the fragment on stderr; the fake key must never appear in captured output.
run_case() {
    name=$1
    expect_rc=$2
    fragment=$3
    shift 3
    if [ "${1:-}" = "--" ]; then
        shift
    fi

    out="$scratch/$name.out"
    err="$scratch/$name.err"
    set +e
    case $key_mode in
        missing)
            env -u OPENCODE_API_KEY "$launcher" "$@" >"$out" 2>"$err"
            ;;
        empty)
            env OPENCODE_API_KEY= "$launcher" "$@" >"$out" 2>"$err"
            ;;
        unrelated)
            env -u OPENCODE_API_KEY OTHER_SECRET=ignore-me \
                "$launcher" "$@" >"$out" 2>"$err"
            ;;
        value)
            env OPENCODE_API_KEY="$fake_key" "$launcher" "$@" >"$out" 2>"$err"
            ;;
        *)
            echo "test_launcher: unknown key mode '$key_mode'" >&2
            exit 2
            ;;
    esac
    rc=$?
    set -e

    if [ "$rc" -ne "$expect_rc" ]; then
        echo "case $name: rc=$rc expected $expect_rc" >&2
        failures=$((failures + 1))
        return
    fi
    if [ -n "$fragment" ] && ! grep -Fq "$fragment" "$err"; then
        echo "case $name: stderr missing '$fragment': $(cat "$err")" >&2
        failures=$((failures + 1))
        return
    fi
    if grep -Fq "$fake_key" "$out" "$err"; then
        echo "case $name: fake key leaked into captured output" >&2
        failures=$((failures + 1))
    fi
}

# 1. Missing environment key.
key_mode=missing
run_case missing-key 1 "OPENCODE_API_KEY not found" -- --port 0

# 2. Empty environment key.
key_mode=empty
run_case empty-key 1 "OPENCODE_API_KEY not found" -- --port 0

# 3. Unrelated environment variables do not provide a key.
key_mode=unrelated
run_case unrelated-env 1 "OPENCODE_API_KEY not found" -- --port 0

# 4. Valid environment key: the launcher must exec the binary (--help exits 0)
#    and the key must not leak into stdout/stderr.
key_mode=value
run_case valid-key-help 0 "" -- --help

if [ "$failures" -ne 0 ]; then
    echo "test_launcher: $failures case(s) failed" >&2
    exit 1
fi

# Hygiene: the fake key must never appear in any captured output.
for captured in "$scratch"/*.out "$scratch"/*.err; do
    [ -f "$captured" ] || continue
    if grep -Fq "$fake_key" "$captured"; then
        echo "test_launcher: fake key found in $captured" >&2
        exit 1
    fi
done

rm -rf "$scratch"
echo "launcher checks passed"

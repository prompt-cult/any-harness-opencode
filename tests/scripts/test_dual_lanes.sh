#!/bin/sh
# Verify the Zen and Go lanes run as independent loopback daemons from the
# same committed start/stop scripts: distinct ports, distinct PID files and
# logs, distinct health identity, and stop-by-port targeting only one lane.
# No real credentials are used. POSIX sh only.

set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
scratch="$repo_root/.tmp/dual-lane-test"
fake_root="$scratch/fakeroot"
proxy_bin=${PROXY_BIN:-$repo_root/target/debug/any-harness-opencode}

if [ ! -x "$proxy_bin" ]; then
    echo "test_dual_lanes: PROXY_BIN not found or not executable: $proxy_bin" >&2
    exit 2
fi
if ! command -v nc >/dev/null 2>&1; then
    echo "test_dual_lanes: nc is required" >&2
    exit 2
fi

fake_key="sk-test-dual-lane-fake"

rm -rf "$scratch"
mkdir -p "$fake_root/bin" \
    "$fake_root/target/release" \
    "$fake_root/run"
cp "$repo_root/bin/any-harness-opencode" "$fake_root/bin/"
cp "$repo_root/bin/any-harness-opencode-start" "$fake_root/bin/"
cp "$repo_root/bin/any-harness-opencode-stop" "$fake_root/bin/"
ln -s "$proxy_bin" "$fake_root/target/release/any-harness-opencode"

export OPENCODE_API_KEY="$fake_key"

start="$fake_root/bin/any-harness-opencode-start"
stop="$fake_root/bin/any-harness-opencode-stop"
run_dir="$fake_root/run"
zen_pid="$run_dir/any-harness-opencode.pid"
zen_out="$run_dir/any-harness-opencode.out.log"
zen_err="$run_dir/any-harness-opencode.err.log"
go_pid="$run_dir/any-harness-opencode-go.pid"
go_out="$run_dir/any-harness-opencode-go.out.log"
go_err="$run_dir/any-harness-opencode-go.err.log"

free_port() {
    base=$1
    i=0
    while [ "$i" -lt 200 ]; do
        candidate=$((base + i))
        if ! nc -z -w 1 127.0.0.1 "$candidate" 2>/dev/null; then
            printf '%s\n' "$candidate"
            return 0
        fi
        i=$((i + 1))
    done
    return 1
}

# Disjoint ranges so both ports are picked before either server binds (a
# second pick from the same range could race the first server's bind).
zen_port=$(free_port 20090)
go_port=$(free_port 25090)

health_json() {
    port=$1
    printf 'GET /health HTTP/1.1\r\nHost: 127.0.0.1:%s\r\nConnection: close\r\n\r\n' "$port" \
        | nc -w 3 127.0.0.1 "$port" 2>/dev/null || true
}

# Start Zen on zen_port (default upstream base) and Go on go_port (explicit
# Go upstream base). Both must come up at the same time with distinct PID
# files and logs.
if ! ANY_HARNESS_OPENCODE_READY_TIMEOUT=20 "$start" "$zen_port" \
    >"$scratch/zen-start.out" 2>"$scratch/zen-start.err"; then
    echo "test_dual_lanes: zen start failed" >&2
    cat "$scratch/zen-start.err" >&2
    exit 1
fi
if ! ANY_HARNESS_OPENCODE_READY_TIMEOUT=20 "$start" "$go_port" "https://opencode.ai/inference/go" \
    >"$scratch/go-start.out" 2>"$scratch/go-start.err"; then
    echo "test_dual_lanes: go start failed" >&2
    cat "$scratch/go-start.err" >&2
    exit 1
fi

if [ ! -f "$zen_pid" ]; then
    echo "test_dual_lanes: zen pid file missing" >&2
    exit 1
fi
if [ ! -f "$go_pid" ]; then
    echo "test_dual_lanes: go pid file missing" >&2
    exit 1
fi

zen_health=$(health_json "$zen_port")
go_health=$(health_json "$go_port")

case $zen_health in
    *'"proxy":"any-harness-opencode-zen"'*) ;;
    *)
        echo "test_dual_lanes: zen health wrong: $zen_health" >&2
        exit 1
        ;;
esac
case $go_health in
    *'"proxy":"any-harness-opencode-go"'*) ;;
    *)
        echo "test_dual_lanes: go health wrong: $go_health" >&2
        exit 1
        ;;
esac

for log in "$zen_out" "$zen_err" "$go_out" "$go_err"; do
    if grep -Fq "$fake_key" "$log"; then
        echo "test_dual_lanes: key leaked into log: $log" >&2
        exit 1
    fi
done
case $zen_health in
    *"$fake_key"*) echo "test_dual_lanes: key leaked into zen health" >&2; exit 1 ;;
esac
case $go_health in
    *"$fake_key"*) echo "test_dual_lanes: key leaked into go health" >&2; exit 1 ;;
esac

# Stop the Go lane by port: the Zen daemon must stay up.
if ! "$stop" "$go_port" >"$scratch/go-stop.out" 2>"$scratch/go-stop.err"; then
    echo "test_dual_lanes: stop-by-port failed" >&2
    cat "$scratch/go-stop.err" >&2
    exit 1
fi
if [ -f "$go_pid" ]; then
    echo "test_dual_lanes: go pid file remains after stop-by-port" >&2
    exit 1
fi
if ! nc -z -w 2 127.0.0.1 "$zen_port" 2>/dev/null; then
    echo "test_dual_lanes: zen daemon died when go was stopped" >&2
    exit 1
fi

# Stop the Zen lane with the default (no port).
"$stop" >"$scratch/zen-stop.out" 2>"$scratch/zen-stop.err"
if [ -f "$zen_pid" ]; then
    echo "test_dual_lanes: zen pid file remains after stop" >&2
    exit 1
fi

rm -rf "$scratch"
echo "dual lane checks passed"

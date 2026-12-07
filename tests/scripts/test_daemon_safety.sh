#!/bin/sh
# Boot the loopback daemon (bin/any-harness-opencode-start) in a fake repo
# root with a synthetic key and verify: readiness, PID-file contents,
# loopback-only listener, health output, log hygiene, and stop behavior.
# No real credentials are used. POSIX sh only.

set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
scratch="$repo_root/.tmp/daemon-safety"
fake_root="$scratch/fakeroot"
proxy_bin=${PROXY_BIN:-$repo_root/target/debug/any-harness-opencode}

if [ ! -x "$proxy_bin" ]; then
    echo "test_daemon: PROXY_BIN not found or not executable: $proxy_bin" >&2
    exit 2
fi
if ! command -v nc >/dev/null 2>&1; then
    echo "test_daemon: nc is required" >&2
    exit 2
fi

fake_key="sk-test-daemon-fake"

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
pid_file="$run_dir/any-harness-opencode.pid"
out_log="$run_dir/any-harness-opencode.out.log"
err_log="$run_dir/any-harness-opencode.err.log"

# Pick a free loopback port.
port=0
i=0
while [ "$i" -lt 200 ]; do
    candidate=$((19090 + i))
    if ! nc -z -w 1 127.0.0.1 "$candidate" 2>/dev/null; then
        port=$candidate
        break
    fi
    i=$((i + 1))
done
if [ "$port" -eq 0 ]; then
    echo "test_daemon: no free port found" >&2
    exit 2
fi

if ! ANY_HARNESS_OPENCODE_READY_TIMEOUT=20 "$start" "$port" \
    >"$scratch/start.out" 2>"$scratch/start.err"; then
    echo "test_daemon: start failed" >&2
    cat "$scratch/start.err" >&2
    exit 1
fi

if [ ! -f "$pid_file" ]; then
    echo "test_daemon: pid file missing" >&2
    exit 1
fi
read -r pid_file_pid pid_file_port < "$pid_file" || true
if [ "$pid_file_port" != "$port" ]; then
    echo "test_daemon: pid file port $pid_file_port != $port" >&2
    exit 1
fi
case $pid_file_pid in
    ''|*[!0-9]*)
        echo "test_daemon: pid file pid not numeric: $pid_file_pid" >&2
        exit 1
        ;;
esac
if grep -Fq "$fake_key" "$pid_file"; then
    echo "test_daemon: key leaked into pid file" >&2
    exit 1
fi

health=$(printf 'GET /health HTTP/1.1\r\nHost: 127.0.0.1:%s\r\nConnection: close\r\n\r\n' "$port" \
    | nc -w 3 127.0.0.1 "$port" || true)
if [ -z "$health" ]; then
    echo "test_daemon: health query failed" >&2
    exit 1
fi
case $health in
    *"$fake_key"*)
        echo "test_daemon: key leaked into health body" >&2
        exit 1
        ;;
esac
case $health in
    HTTP/1.*" 200 "*)
        ;;
    *)
        echo "test_daemon: health not 200: $health" >&2
        exit 1
        ;;
esac

for log in "$out_log" "$err_log"; do
    if grep -Fq "$fake_key" "$log"; then
        echo "test_daemon: key leaked into log: $log" >&2
        exit 1
    fi
done

# Loopback-only enforcement: the listening address must be 127.0.0.1.
if command -v lsof >/dev/null 2>&1; then
    listening=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN -a -p "$pid_file_pid" 2>/dev/null || true)
    case $listening in
        *"127.0.0.1:$port"*)
            ;;
        *)
            echo "test_daemon: listener is not loopback-only: $listening" >&2
            exit 1
            ;;
    esac
fi

"$stop" >"$scratch/stop.out" 2>"$scratch/stop.err"

if [ -f "$pid_file" ]; then
    echo "test_daemon: pid file remains after stop" >&2
    exit 1
fi
if kill -0 "$pid_file_pid" 2>/dev/null; then
    echo "test_daemon: process still alive after stop" >&2
    exit 1
fi

rm -rf "$scratch"
echo "daemon safety checks passed"

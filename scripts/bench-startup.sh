#!/usr/bin/env bash
# Measures CLI startup latency and app startup + idle memory.
set -euo pipefail
cd /home/ubuntu/repos/studium
export STUDIUM_PDFIUM_LIBRARY=$PWD/vendor/pdfium/linux-x64/lib/libpdfium.so
BIN=./target/release/studium

echo "== cli startup (studium search on the demo library, 20 runs) =="
export HOME=/home/ubuntu/studium-demo-data/home
# warmup
$BIN search attention >/dev/null 2>&1 || true
total=0
for i in $(seq 20); do
  start=$(date +%s%N)
  $BIN search attention >/dev/null 2>&1
  end=$(date +%s%N)
  total=$((total + end - start))
done
echo "cli_search_startup_ms=$((total / 20 / 1000000))"

echo "== app startup to window + idle rss =="
pkill -f "release/studium-app" 2>/dev/null || true
sleep 1
start=$(date +%s%N)
GALLIUM_DRIVER=softpipe XAUTHORITY=/home/ubuntu/.Xauthority DISPLAY=:0 nohup ./target/release/studium-app >/tmp/bench-app.log 2>&1 &
APP_PID=$!
for i in $(seq 120); do
  if xdotool search --name "Studium" >/dev/null 2>&1; then break; fi
  sleep 0.25
done
end=$(date +%s%N)
echo "app_window_ms=$(( (end - start) / 1000000 ))"
sleep 4
RSS=$(awk '/VmRSS/{print $2}' /proc/$APP_PID/status 2>/dev/null || echo 0)
echo "app_idle_rss_kb=$RSS"
echo "pid=$APP_PID"

#!/bin/bash
# Tanıtım ortamı: sahte ev /home/alex olarak görünür (bwrap), kendi soketi, kendi indeksi.
# Hasan'ın evi bu görünümde yoktur; servisine ve ayarına dokunulmaz.
S=/var/tmp/st
B=(bwrap --dev-bind / / --tmpfs /home --bind $S/alex /home/alex --ro-bind /home/hasan/.local/bin /home/hasan/.local/bin
   env -i PATH="$PATH" HOME=/home/alex XDG_RUNTIME_DIR=$S/run SCOUR_LANG=${DIL:-en} LANG=${YEREL:-en_US.UTF-8} TZ=UTC)
mkdir -p $S/run $S/index; chmod 700 $S/run
if ! [ -S $S/run/s.sock ] || ! kill -0 $(cat $S/scourd.pid 2>/dev/null) 2>/dev/null; then
  setsid "${B[@]}" /home/hasan/.local/bin/scourd --config $S/config.toml --socket $S/run/s.sock >$S/scourd.log 2>&1 &
  echo $! > $S/scourd.pid; sleep 2
fi
setsid "${B[@]}" /home/hasan/.local/bin/scour-web --port 7699 --socket $S/run/s.sock --no-open --no-launch >$S/web.log 2>&1 &
echo $! > $S/web.pid
if ! curl -s http://127.0.0.1:9377/json/version >/dev/null; then
  env -i PATH="$PATH" HOME=$S/chromehome XDG_RUNTIME_DIR=$S/run chromium --headless=new --remote-debugging-port=9377 --user-data-dir=$S/chrome --window-size=1280,800 --hide-scrollbars --force-device-scale-factor=2 --autoplay-policy=no-user-gesture-required about:blank >$S/chrome.log 2>&1 &
  echo $! > $S/chrome.pid
fi
sleep 2; grep -o 'http://[^ ]*' $S/web.log | head -1 > $S/url; cat $S/url

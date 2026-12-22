#!/bin/sh
# Schedules release-dame.mjs --sync hourly on this Mac, in a checkout of its
# own so it never touches the one you work in. Run again to update the schedule.
# Remove: launchctl bootout gui/$(id -u)/com.musicbydame.rbxport-sync, then
# delete the plist and the checkout.
set -eu

label=com.musicbydame.rbxport-sync
# No spaces in this path: the bundled LAME build breaks on them.
checkout="$HOME/.rbxport-dame-sync"
plist="$HOME/Library/LaunchAgents/$label.plist"
log="$HOME/Library/Logs/$label.log"

if [ ! -d "$checkout" ]; then
  git clone --no-tags --origin fork https://github.com/musicbydame/rbxport-dame.git "$checkout"
  git -C "$checkout" remote add origin https://github.com/chrisle/rbxport.git
  git -C "$checkout" config user.name "$(git config user.name)"
  git -C "$checkout" config user.email "$(git config user.email)"
  touch "$checkout/.git/dame-sync"
fi

cat > "$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key>
  <array>
    <string>$(command -v node)</string>
    <string>$checkout/scripts/release-dame.mjs</string>
    <string>--sync</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key><string>$HOME/.cargo/bin:$(dirname "$(command -v node)"):/usr/bin:/bin:/usr/sbin:/sbin</string>
    <key>NODE_OPTIONS</key><string>--no-experimental-webstorage</string>
  </dict>
  <key>StartInterval</key><integer>3600</integer>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>$log</string>
  <key>StandardErrorPath</key><string>$log</string>
</dict>
</plist>
PLIST
plutil -lint "$plist"
launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
launchctl bootstrap "gui/$(id -u)" "$plist"
echo "Checks chrisle/rbxport every hour. Log: $log"

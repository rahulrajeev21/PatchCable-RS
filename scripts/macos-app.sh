#!/bin/sh
# Builds a Mac app in target/macos. macOS only lets a real app ask for permission to capture sound.
#   scripts/macos-app.sh          builds PatchCable.app
#   scripts/macos-app.sh trial    builds "PatchCable Trial.app", which checks audio and prints a report
#
# After each rebuild, macOS asks for permission again, because the app is not signed by a known developer. To avoid
# that, set PATCHCABLE_SIGN_AS to the name of a code signing certificate in your keychain.
set -eu
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.4

case "${1:-app}" in
app)
    name="PatchCable" id="com.github.rahulrajeev21.patchcable" program=target/release/patchcable
    cargo build --release -p patchcable-app
    ;;
trial)
    name="PatchCable Trial" id="com.github.rahulrajeev21.patchcable.trial" program=target/release/examples/trial
    cargo build --release -p patchcable-audio --example trial
    ;;
*)
    echo "usage: $0 [app|trial]" >&2
    exit 2
    ;;
esac

app="target/macos/$name.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$program" "$app/Contents/MacOS/patchcable"
cp assets/patchcable.icns "$app/Contents/Resources/"
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$name</string>
    <key>CFBundleIdentifier</key><string>$id</string>
    <key>CFBundleExecutable</key><string>patchcable</string>
    <key>CFBundleIconFile</key><string>patchcable</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>LSMinimumSystemVersion</key><string>14.4</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSAudioCaptureUsageDescription</key>
    <string>PatchCable captures the apps you plug in, to play them on the outputs you choose.</string>
    <key>NSMicrophoneUsageDescription</key>
    <string>PatchCable listens to the inputs you plug in, to play them on the outputs you choose.</string>
</dict>
</plist>
PLIST
codesign --force --sign "${PATCHCABLE_SIGN_AS:--}" "$app"
echo "$PWD/$app"

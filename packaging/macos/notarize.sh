#!/bin/sh
# Has Apple notarize a signed .app (sent as a zip) or .dmg and staples the ticket to it, so that
# Gatekeeper accepts it also offline. Used by the release workflow:
#
#   sh packaging/macos/notarize.sh dist/dmg/UmlCraft.app
#
# Needs an App Store Connect API key: APPLE_API_KEY_FILE (the .p8 file), APPLE_API_KEY_ID and
# APPLE_API_ISSUER.
set -eu

path=$1
case "$path" in
  *.app)
    upload="${RUNNER_TEMP:-/tmp}/$(basename "$path" .app).zip"
    /usr/bin/ditto -c -k --keepParent "$path" "$upload"
    ;;
  *) upload=$path ;;
esac

result="${RUNNER_TEMP:-/tmp}/notarize.json"
xcrun notarytool submit "$upload" --key "$APPLE_API_KEY_FILE" --key-id "$APPLE_API_KEY_ID" \
  --issuer "$APPLE_API_ISSUER" --wait --timeout 30m --output-format json > "$result"
id=$(plutil -extract id raw "$result")
status=$(plutil -extract status raw "$result")
echo "Notarization $id of $(basename "$path"): $status"
if [ "$status" != Accepted ]; then
  # Apple's log names each file it refused and why.
  xcrun notarytool log "$id" --key "$APPLE_API_KEY_FILE" --key-id "$APPLE_API_KEY_ID" \
    --issuer "$APPLE_API_ISSUER" || true
  exit 1
fi
[ "$upload" = "$path" ] || rm "$upload"
xcrun stapler staple "$path"

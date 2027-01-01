app=$1
d="$HOME/Library/Application Support/now.kova.perch"; mkdir -p "$d"
python3 me/probe/server.py > hits.txt & 
sleep 2; curl -s -o /dev/null -w 'curl %{http_code}\n' http://127.0.0.1:8123/HIT-curl
plutil -p "$app/Contents/Info.plist" | grep -A5 -i transport
go() {
  for host in 127.0.0.1 localhost; do
    echo "{\"version\":1,\"urls\":[\"http://$host:8123/\"],\"left\":0,\"right\":null,\"ratio\":50}" > "$d/workspace-v1.json"
    : > hits.txt; "$app/Contents/MacOS/perch" > log.txt 2>&1 & p=$!; sleep 6
    osascript -e 'tell application "System Events" to keystroke "b" using {command down, shift down}'; sleep 6
    echo "== HITS $1 $host"; tr -d '\0' < hits.txt; grep ' -> ' log.txt | cut -c1-60; echo "== END"; kill $p; sleep 1
  done
}
go as-built
/usr/libexec/PlistBuddy -c 'Add :NSAppTransportSecurity dict' -c 'Add :NSAppTransportSecurity:NSAllowsArbitraryLoadsInWebContent bool true' "$app/Contents/Info.plist"
codesign --force --deep -s - "$app"
go with-ats-key

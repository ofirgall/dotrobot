#!/bin/sh
# A tiny stand-in for the `claude` CLI: one marketplace (named by $FAKE_MARKET) and a plugin
# list, kept in files under $CLAUDE_CONFIG_DIR/fake. $FAKE_REWRITE makes `plugin install`
# rewrite that dir's settings.json the way a CLI that touches user settings would; $FAKE_LOG
# gets one line per call: `<config dir>|<cwd>|<args>`.
D="$CLAUDE_CONFIG_DIR"
R="$D/fake"
mkdir -p "$R"
[ -n "$FAKE_LOG" ] && printf '%s|%s|%s\n' "$D" "$PWD" "$*" >> "$FAKE_LOG"
M="${FAKE_MARKET:-mk}"
case "$1 $2 $3" in
"plugin marketplace list")
  if [ -f "$R/market" ]; then
    read -r kind value < "$R/market"
    if [ "$kind" = github ]; then
      case "$value" in
        *'#'*) printf '[{"name":"%s","source":"github","repo":"%s","ref":"%s"}]\n' "$M" "${value%%#*}" "${value#*#}" ;;
        *) printf '[{"name":"%s","source":"github","repo":"%s"}]\n' "$M" "$value" ;;
      esac
    else
      printf '[{"name":"%s","source":"directory","path":"%s"}]\n' "$M" "$value"
    fi
  else
    echo '[]'
  fi ;;
"plugin marketplace add")
  case "$4" in
    /*) echo "directory $4" > "$R/market" ;;
    *) echo "github $4" > "$R/market" ;;
  esac
  echo added ;;
"plugin marketplace update")
  echo refreshed ;;
"plugin marketplace remove")
  rm -f "$R/market"
  echo removed ;;
"plugin list --json")
  printf '['
  sep=''
  if [ -f "$R/plugins" ]; then
    while read -r id ver; do
      printf '%s{"id":"%s","version":"%s","scope":"user","enabled":true}' "$sep" "$id" "$ver"
      sep=','
    done < "$R/plugins"
  fi
  printf ']\n' ;;
"plugin install "*)
  if [ -n "$FAKE_REWRITE" ]; then echo '{"rewritten":true}' > "$D/settings.json"; fi
  if grep -q "^$3 " "$R/plugins" 2>/dev/null; then
    echo "$3 is already installed"
  else
    echo "$3 1.0.0" >> "$R/plugins"
    # $FAKE_TIP: a fresh install lands the marketplace's newest commit in the registry.
    if [ -n "$FAKE_TIP" ]; then
      mkdir -p "$D/plugins"
      printf '{"version":2,"plugins":{"%s":[{"scope":"user","gitCommitSha":"%s"}]}}\n' "$3" "$FAKE_TIP" > "$D/plugins/installed_plugins.json"
    fi
    echo installed
  fi ;;
"plugin update "*)
  sed "s|^$3 .*|$3 2.0.0|" "$R/plugins" > "$R/plugins.new" && mv "$R/plugins.new" "$R/plugins"
  echo updated ;;
"plugin uninstall "*)
  grep -v "^$3 " "$R/plugins" > "$R/plugins.new"
  mv "$R/plugins.new" "$R/plugins"
  echo uninstalled ;;
*)
  echo "fake claude: unexpected: $*" >&2
  exit 2 ;;
esac

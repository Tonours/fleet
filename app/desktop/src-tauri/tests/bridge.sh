# Stands for `fleet phone enroll` and `fleet phone bridge` in phone.rs: `$1` is
# the key that opened the session. Without a reply to give, it cuts the connection.
# With `late`, it takes that many seconds for each.
cd "$(dirname "$0")" || exit 1

if [ "$1" = enroll ]; then
  [ "$SSH_ORIGINAL_COMMAND" = enroll ] && IFS= read -r line || exit 1
  printf '%s\n' "$line" > enrolled
  if [ -f ends ]; then
    cat ends
    exit
  fi
  key() { sed 's/.*"'"$1"'":"\([^"]*\)".*/\1/' enrolled; }
  sum=$(printf 'fleet-phone-check:1\n%s\n%s\n%s\n' "$(cat pairing)" "$(key everyday)" "$(key decision)" |
    { sha256sum 2> /dev/null || shasum -a 256; } | cut -c 1-8)
  printf '%06d' $((0x$sum % 1000000)) > check
  if [ -f wrong ]; then printf '%06d' $(((0x$sum + 1) % 1000000)) > check; fi
  printf '{"ok":true,"state":"waiting","check":"%s"}\n' "$(cat check)"
  until [ -f owner ]; do
    [ -f enrolled ] || exit
    sleep 0.02
  done
  if [ "$(cat owner)" != yes ]; then
    cat owner
    exit
  fi
  for name in everyday decision; do
    printf 'restrict,command="exec sh %s/bridge.sh %s" %s\n' "$PWD" "$name" "$(key "$name")"
  done > authorized_keys
  printf '{"ok":true,"state":"paired","phone":"ph-1"}\n'
  exit
fi

while line=$(head -n 1) && [ -n "$line" ]; do
  printf '%s %s %s %s\n' "$PPID" "$1" "$SSH_ORIGINAL_COMMAND" "$line" >> requests
  if [ -f late ]; then sleep "$(cat late)"; fi
  ask=$(printf '%s' "$line" | sed -n 's/^{"id":"\([^"]*\)","method":"\([^"]*\)".*/\1 \2/p')
  method=${ask#* }
  reply=replies/$SSH_ORIGINAL_COMMAND/$method
  if [ ! -f "$reply" ]; then
    kill "$PPID"
    exit
  fi
  printf '{"id":"%s",%s\n' "${ask% *}" "$(cat "$reply")"
  case $1:$method in everyday:* | *:hello | *:status) ;; *) exit ;; esac
done

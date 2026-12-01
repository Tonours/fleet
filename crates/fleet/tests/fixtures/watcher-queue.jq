# Verbatim QUEUE_JQ of the review-watch-ctl.sh (differential test reference).

  (.skips // {}) as $s
  | [(.seen // {}) | to_entries[] | {ref: .key, skill: "-", head: .value.head, since: .value.at, log: "-", state: .value.decision}] as $seen
  | [.runs[] | . as $r | {ref, skill, head, since, ended: (.closed // .since), log: (.log // "-"),
      state: (if $r.state == "starting" then "running"
              elif ($s[$r.ref + "@" + $r.head] != null and ($r.state | IN("queued", "settling", "failed"))) then "skipped " + $s[$r.ref + "@" + $r.head]
              else $r.state end)}] as $runs
  | [$s | to_entries[] | select(.key as $k | $runs | map(.ref + "@" + .head) | index($k) | not)
      | {ref: (.key | sub("@[^@]*$"; "")), skill: "-", head: (.key | sub("^.*@"; "")), since: null, log: "-", state: ("skipped " + .value), solo: true}] as $solo
  | ($solo + $runs + $seen) | group_by(.ref)
  | map(if any(.[]; .solo)
      then (if any(.[]; .state == "running") then (map(select(.state == "running")) | max_by(.since)) else map(select(.solo))[0] end)
      else max_by(.since) end)
  | map(select(.state != "done" or (.ended // 0) >= $cut))
  | sort_by(.ref)[]
  | [(.ref | sub("#.*"; "")), ("#" + (.ref | sub(".*#"; ""))), .skill, .state, (if .since == null then "-" else (.since | todate) end), .log] | @tsv

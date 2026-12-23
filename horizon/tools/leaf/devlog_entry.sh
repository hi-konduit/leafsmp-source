#!/bin/sh
# Print the facts for one DEVLOG day (default: today): commits by the owner and the workers, and the work window.
# Usage: tools/leaf/devlog_entry.sh [YYYY-MM-DD]   -- paste the result into docs/leaf-mods/DEVLOG.md and add the summary.
D=${1:-$(date +%F)}
git log --all --author=angelo --author=Codex --since="$D 00:00" --until="$D 23:59:59" \
  --format='%ad %s' --date=format-local:'%H:%M' | sort -u | awk -v d="$D" '
  {n++; if(n==1)lo=$1; hi=$1; if(n<=8)s[n]=$0}
  END{ if(!n){print "### " d "\nNo commits."; exit}
       print "### " d; print n " commits, first " lo ", last " hi " (a work window, not hours worked)";
       for(i=1;i<=n&&i<=8;i++) print "- " s[i] }'

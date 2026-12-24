# ADHD's prompt for fish: folder, Git branch, time, and whether the last command worked.
function fish_prompt
    set -l ok $status
    set -l width (math "max(16, $COLUMNS)")
    set -l limit (math "max(6, floor($width * 0.42))")
    set -l name (string split -r -m1 / -- $PWD)[-1]
    test -z "$name"; and set name /
    test "$PWD" = "$HOME"; and set name '~'
    set -l branch ''
    set -l repo $PWD
    while test -n "$repo"
        set -l git ''
        if test -d "$repo/.git"
            set git "$repo/.git"
        else if test -f "$repo/.git"
            read -l line <"$repo/.git"
            set git (string replace 'gitdir: ' '' -- $line)
            string match -q '/*' -- $git; or set git "$repo/$git"
        end
        if test -n "$git"
            if test -r "$git/HEAD"
                read -l line <"$git/HEAD"
                if string match -q 'ref: refs/heads/*' -- $line
                    set branch (string replace 'ref: refs/heads/' '' -- $line)
                else
                    set branch (string sub -l 8 -- $line)
                end
            end
            if test "$repo" != "$PWD"
                set name (string split -r -m1 / -- $repo)[-1]/(string sub -s (math (string length -- $repo) + 2) -- $PWD)
            end
            break
        end
        set repo (string replace -r '/[^/]*$' '' -- $repo)
    end
    set name (string replace -ra '[[:cntrl:]]' '' -- $name)
    set branch (string replace -ra '[[:cntrl:]]' '' -- $branch)
    test (string length -- $name) -gt $limit; and set name …(string sub -s (math "2 - $limit") -- $name)
    test (string length -- "$branch") -gt $limit; and set branch (string sub -l (math "$limit - 1") -- $branch)…
    set -l used (math (string length -- $name) + 12)
    set -l e \e
    printf '%s' $e'[38;2;133;118;171m╭─' $e'[38;2;255;91;173m' $e'[48;2;255;91;173;38;2;25;15;47m ' \
        $e'[48;2;60;40;95;38;2;255;91;173m' $e'[38;2;242;233;255m  ' $name ' ' $e'[0m' $e'[38;2;60;40;95m'
    if test -n "$branch"; and test (math $used + (string length -- $branch) + 6) -lt $width
        printf '%s' $e'[38;2;82;246;236m   ' $branch
        set used (math $used + (string length -- $branch) + 4)
    end
    test (math $used + 12) -lt $width; and printf '%s' $e'[38;2;133;118;171m  ·   ' (date +%H:%M)
    printf '%s\n%s' $e'[0m' $e'[38;2;133;118;171m╰─'
    if test $ok -eq 0
        printf '%s' $e'[38;2;82;246;236m❯'
    else
        printf '%s' $e'[38;2;255;91;173m✕'
    end
    printf '%s ' $e'[0m'
end

function music; $ADHD_EXE --music $argv; end
type -q play; or function play; music toggle; end
type -q skip; or function skip; music next; end
type -q prev; or function prev; music previous; end
type -q np; or function np; music status; end

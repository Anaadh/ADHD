[[ -r ~/.bashrc ]] && source ~/.bashrc
function music { "$ADHD_EXE" --music "$@"; }
function play { music toggle; }
function skip { music next; }
function prev { music previous; }
function np { music status; }

if (( ! ADHD_PLAIN )); then
  _adhd_prompt() {
    local result=$? mark=86 glyph=❯
    ((result)) && { mark=205; glyph=✕; }
    ADHD_BRANCH=$(git symbolic-ref --short -q HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null)
    PS1='\[\e[38;5;103m\]╭─\[\e[48;5;205;38;5;17m\] ⚡ \[\e[48;5;60;38;5;231m\] \W \[\e[0;38;5;86m\]${ADHD_BRANCH:+   $ADHD_BRANCH}  \[\e[38;5;103m\]\A\n╰─\[\e[38;5;'"$mark"'m\]'"$glyph"'\[\e[0m\] '
    return "$result"
  }
  PROMPT_COMMAND+=(_adhd_prompt)
fi

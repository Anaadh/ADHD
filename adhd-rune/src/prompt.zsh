# This file lives under ADHD's data directory. Restore the user's startup paths first.
if [[ -n $ADHD_ZDOTDIR ]]; then
  export ZDOTDIR=$ADHD_ZDOTDIR
else
  unset ZDOTDIR
fi
unset ADHD_ZDOTDIR
if (( ! ADHD_PLAIN )); then
  typeset -g POWERLEVEL9K_INSTANT_PROMPT=off
  setopt prompt_cr
fi
[[ -r ${ZDOTDIR:-$HOME}/.zshrc ]] && source "${ZDOTDIR:-$HOME}/.zshrc"

function music { "$ADHD_EXE" --music "$@" }
function play { music toggle }
function skip { music next }
function prev { music previous }
function np { music status }

if (( ! ADHD_PLAIN )); then
  function _adhd_prompt {
    local result=$? branch
    branch=$(git symbolic-ref --short -q HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null)
    # Keep repository names literal even when the shell enables PROMPT_SUBST.
    unsetopt prompt_subst
    setopt prompt_cr
    branch=${branch//\%/%%}
    PROMPT=$'%F{103}╭─%K{205}%F{17} ⚡ %K{60}%F{231} %1~ %k%F{86}'"${branch:+   $branch}"$'  %F{103}%D{%H:%M}\n╰─%(?.%F{86}❯.%F{205}✕)%f '
    RPROMPT=''
    return $result
  }
  autoload -Uz add-zsh-hook
  add-zsh-hook precmd _adhd_prompt
fi

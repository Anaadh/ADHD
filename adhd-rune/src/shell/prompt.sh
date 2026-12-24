# ADHD's prompt for bash and zsh: folder, Git branch, time, and whether the last command worked.
# The names go into variables that the prompt refers to, so a folder named $(command) stays text.

__adhd_look() {
    local dir=$PWD repo=$PWD git='' line='' width=${COLUMNS:-80} limit
    __adhd_name=${dir##*/}
    __adhd_branch=''
    __adhd_time=''
    [ -n "$__adhd_name" ] || __adhd_name=/
    [ "$dir" = "$HOME" ] && __adhd_name='~'
    while [ -n "$repo" ]; do
        if [ -d "$repo/.git" ]; then
            git=$repo/.git
        elif [ -f "$repo/.git" ]; then
            # A worktree or a submodule: the file names the real folder.
            IFS= read -r line < "$repo/.git"
            git=${line#gitdir: }
            case $git in /*) ;; *) git=$repo/$git ;; esac
        fi
        if [ -n "$git" ]; then
            line=''
            [ -r "$git/HEAD" ] && IFS= read -r line < "$git/HEAD"
            case $line in
                'ref: refs/heads/'*) __adhd_branch=${line#ref: refs/heads/} ;;
                *) __adhd_branch=${line:0:8} ;;
            esac
            [ "$repo" != "$dir" ] && __adhd_name=${repo##*/}/${dir#"$repo"/}
            break
        fi
        repo=${repo%/*}
    done
    __adhd_name=${__adhd_name//[[:cntrl:]]/}
    __adhd_branch=${__adhd_branch//[[:cntrl:]]/}
    [ "$width" -ge 16 ] || width=16
    limit=$((width * 42 / 100))
    [ "$limit" -ge 6 ] || limit=6
    [ ${#__adhd_name} -gt $limit ] && __adhd_name=…${__adhd_name:$((${#__adhd_name} - limit + 1))}
    [ ${#__adhd_branch} -gt $limit ] && __adhd_branch=${__adhd_branch:0:$((limit - 1))}…
    local used=$((${#__adhd_name} + 12))
    if [ -n "$__adhd_branch" ] && [ $((used + ${#__adhd_branch} + 6)) -lt "$width" ]; then
        used=$((used + ${#__adhd_branch} + 4))
        __adhd_branch="   $__adhd_branch"
    else
        __adhd_branch=''
    fi
    [ $((used + 12)) -lt "$width" ] && __adhd_time=1
    return 0
}

# $1 and $2 go around what has no width, $3 is an escape character, $4 the time.
__adhd_build() {
    local a=$1 z=$2 e=$3 mark
    local reset="$a$e[0m$z" aqua="$a$e[38;2;82;246;236m$z" pink="$a$e[38;2;255;91;173m$z" dim="$a$e[38;2;133;118;171m$z"
    __adhd_out="$dim╭─$pink$a$e[48;2;255;91;173;38;2;25;15;47m$z "
    __adhd_out="$__adhd_out$a$e[48;2;60;40;95;38;2;255;91;173m$z$a$e[38;2;242;233;255m$z  "
    __adhd_out="$__adhd_out"'${__adhd_name} '"$reset$a$e[38;2;60;40;95m$z$aqua"'${__adhd_branch}'
    [ -n "$__adhd_time" ] && __adhd_out="$__adhd_out$dim  ·   $4"
    mark="$aqua❯"
    [ "$__adhd_status" = 0 ] || mark="$pink✕"
    __adhd_out="$__adhd_out$reset"$'\n'"$dim╰─$mark$reset "
}

if [ -n "$ZSH_VERSION" ]; then
    __adhd_before() { __adhd_status=$?; }
    __adhd_prompt() {
        emulate -L zsh
        __adhd_look
        # zsh expands % in the result.
        __adhd_name=${__adhd_name//\%/%%}
        __adhd_branch=${__adhd_branch//\%/%%}
        __adhd_build '%{' '%}' $'\e' '%D{%H:%M}'
        PROMPT=$__adhd_out
        RPROMPT=''
    }
    setopt prompt_subst
    precmd_functions=(__adhd_before $precmd_functions __adhd_prompt)
else
    __adhd_prompt() {
        __adhd_look
        __adhd_build '\[' '\]' '\e' '\A'
        PS1=$__adhd_out
    }
    PROMPT_COMMAND="__adhd_status=\$?"$'\n'"${PROMPT_COMMAND}"$'\n'"__adhd_prompt"
fi

# The music commands, unless a program or a function already has the name.
music() { "$ADHD_EXE" --music "$@"; }
command -v play > /dev/null 2>&1 || play() { music toggle; }
command -v skip > /dev/null 2>&1 || skip() { music next; }
command -v prev > /dev/null 2>&1 || prev() { music previous; }
command -v np > /dev/null 2>&1 || np() { music status; }

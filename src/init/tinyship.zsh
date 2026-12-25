zmodload zsh/parameter
zmodload zsh/datetime
zmodload zsh/mathfunc

typeset -g TINYSHIP_EXECUTABLE=::TINYSHIP::

prompt_tinyship_precmd() {
    TINYSHIP_STATUS=$? TINYSHIP_PIPE_STATUS=(${pipestatus[@]})
    if (( ${+TINYSHIP_START_TIME} )); then
        TINYSHIP_DURATION=$(( int(rint(EPOCHREALTIME * 1000)) - TINYSHIP_START_TIME ))
        unset TINYSHIP_START_TIME
    else
        unset TINYSHIP_DURATION TINYSHIP_STATUS TINYSHIP_PIPE_STATUS
    fi
    TINYSHIP_JOBS="${#jobstates[*]}"
}

prompt_tinyship_preexec() {
    TINYSHIP_START_TIME=$(( int(rint(EPOCHREALTIME * 1000)) ))
}

autoload -Uz add-zsh-hook
add-zsh-hook precmd prompt_tinyship_precmd
add-zsh-hook preexec prompt_tinyship_preexec

if [[ ${widgets[zle-keymap-select]:-} != user:tinyship-keymap-select ]]; then
    typeset -g TINYSHIP_KEYMAP_SELECT="${${widgets[zle-keymap-select]:-}#user:}"
fi

tinyship-keymap-select() {
    [[ -n $TINYSHIP_KEYMAP_SELECT ]] && $TINYSHIP_KEYMAP_SELECT "$@"
    zle reset-prompt
}

zle -N zle-keymap-select tinyship-keymap-select

export STARSHIP_SHELL="zsh"

VIRTUAL_ENV_DISABLE_PROMPT=1

setopt promptsubst

PROMPT='$("$TINYSHIP_EXECUTABLE" prompt --terminal-width="$COLUMNS" --keymap="${KEYMAP:-}" --status="${TINYSHIP_STATUS:-}" --pipestatus="${TINYSHIP_PIPE_STATUS[*]:-}" --cmd-duration="${TINYSHIP_DURATION:-}" --jobs="$TINYSHIP_JOBS")'
PROMPT2="$("$TINYSHIP_EXECUTABLE" prompt --continuation)"

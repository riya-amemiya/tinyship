tinyship_now() {
    TINYSHIP_NOW=${EPOCHREALTIME:-$(::TINYSHIP:: time)}
    TINYSHIP_NOW=${TINYSHIP_NOW//[^0-9]/}
}

tinyship_preexec() {
    if [[ -n ${TINYSHIP_READY-} ]]; then
        TINYSHIP_READY=
        tinyship_now
        TINYSHIP_START_TIME=$TINYSHIP_NOW
    fi
}

tinyship_precmd_pre() {
    TINYSHIP_STATUS=$? TINYSHIP_DURATION=
    if [[ -n ${TINYSHIP_START_TIME-} ]]; then
        tinyship_now
        TINYSHIP_DURATION=$(( (TINYSHIP_NOW - TINYSHIP_START_TIME) / 1000 ))
        TINYSHIP_START_TIME=
    fi
    local IFS=$' \t\n'
    TINYSHIP_JOBS=($(jobs -pr; jobs -ps))
    return "$TINYSHIP_STATUS"
}

tinyship_precmd_post() {
    PS1="$(::TINYSHIP:: prompt --status="$TINYSHIP_STATUS" --cmd-duration="$TINYSHIP_DURATION" --jobs="${#TINYSHIP_JOBS[@]}")"
    TINYSHIP_READY=1
    return "$TINYSHIP_STATUS"
}

if [[ -z ${EPOCHREALTIME-} ]]; then
    eval "TINYSHIP_DEBUG_TRAP=($(trap -p DEBUG))"
    if [[ ${TINYSHIP_DEBUG_TRAP[2]-} != *tinyship_preexec* ]]; then
        trap -- 'tinyship_preexec "$_"'"${TINYSHIP_DEBUG_TRAP[2]:+; ${TINYSHIP_DEBUG_TRAP[2]}}" DEBUG
    fi
elif [[ ${PS0-} != *TINYSHIP_START_TIME* ]]; then
    PS0='${PS0:0:(TINYSHIP_START_TIME=${EPOCHREALTIME//[^0-9]/})*0}'"${PS0-}"
fi

if [[ ${PROMPT_COMMAND[*]-} != *tinyship_precmd_pre* ]]; then
    PROMPT_COMMAND=tinyship_precmd_pre$'\n'"${PROMPT_COMMAND-}"$'\n\n'tinyship_precmd_post
fi

export STARSHIP_SHELL=bash

PS2="$(::TINYSHIP:: prompt --continuation)"

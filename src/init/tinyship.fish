function fish_prompt
    set -l pipe_status $pipestatus
    set -l last_status $status
    set -l keymap insert
    switch "$fish_key_bindings"
        case fish_hybrid_key_bindings fish_vi_key_bindings fish_helix_key_bindings
            set keymap "$fish_bind_mode"
    end
    set -l job_count (jobs -g 2>/dev/null | count)
    ::TINYSHIP:: prompt --terminal-width="$COLUMNS" --status=$last_status --pipestatus="$pipe_status" --keymap=$keymap --cmd-duration="$CMD_DURATION" --jobs=$job_count
end

set -g VIRTUAL_ENV_DISABLE_PROMPT 1

builtin functions -e fish_mode_prompt

set -gx STARSHIP_SHELL fish

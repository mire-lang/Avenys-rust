# Bash completion for the Mire compiler CLI. Linux only.
[[ ${OSTYPE:-} == linux* ]] || return 0

_mire_complete() {
    local cur prev command current_index
    current_index=${COMP_CWORD:-0}
    cur=${COMP_WORDS[current_index]:-}
    prev=""
    if (( current_index > 0 )); then
        prev=${COMP_WORDS[current_index-1]:-}
    fi
    command=${COMP_WORDS[1]:-}

    if (( current_index == 1 )); then
        COMPREPLY=( $(compgen -W 'run build debug test' -- "$cur") )
        return
    fi

    case "$prev" in
        --runtime) COMPREPLY=( $(compgen -W 'minimal none' -- "$cur") ); return ;;
        --artifact) COMPREPLY=( $(compgen -W 'bin static shared' -- "$cur") ); return ;;
        --bundle) COMPREPLY=( $(compgen -W 'static static-strict dynamic' -- "$cur") ); return ;;
        --security-mode) COMPREPLY=( $(compgen -W 'open strict' -- "$cur") ); return ;;
        --error-format) COMPREPLY=( $(compgen -W 'human short json json-rendered-ansi sarif' -- "$cur") ); return ;;
        --color) COMPREPLY=( $(compgen -W 'auto always never' -- "$cur") ); return ;;
        --opt-level|-O) COMPREPLY=( $(compgen -W '0 1 2 3 s z' -- "$cur") ); return ;;
        -o|--output|--output-dir|--cache-dir|--config|--target|--cpu|--link|--hash|--link-dir|--link-lib|--c-source|--c-include|--cflag|--c-lib|--define|--extern|--extern-lib|--allow-macro|--macro|--no-warn|-W|--deny|--jobs|-j)
            if declare -F _filedir >/dev/null; then _filedir; else COMPREPLY=( $(compgen -f -- "$cur") ); fi
            return
            ;;
    esac

    local common='--help --version --debug --release -O --opt-level --lib-dir --output -o --output-dir --cache-dir --config --target --cpu --runtime --artifact --bundle -L --link -H --hash --link-dir -l --link-lib --error-format --color --verbose -v --show-warn --position --no-warn -W --deny --c-source --c-include --cflag --c-lib --define --security-mode --extern --extern-lib --allow-macro --allow-unsafe --macro'
    case "$command" in
        test) common="$common --no-run --no-categorize --jobs -j --log --lib-dir --cache-dir --show-warn --sh-warn --position --pos -r -d" ;;
        debug) common="$common --tokens -t --ast -p --ir --run -r" ;;
    esac
    if [[ "$cur" == -* ]]; then
        COMPREPLY=( $(compgen -W "$common" -- "$cur") )
    else
        if declare -F _filedir >/dev/null; then _filedir; else COMPREPLY=( $(compgen -f -- "$cur") ); fi
    fi
}

complete -F _mire_complete mire

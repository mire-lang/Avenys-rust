# Bash completion for the Mire quick installer. Linux only.
[[ ${OSTYPE:-} == linux* ]] || return 0

_mire_up_complete() {
    local cur prev current_index
    current_index=${COMP_CWORD:-0}
    cur=${COMP_WORDS[current_index]:-}
    prev=""
    if (( current_index > 0 )); then
        prev=${COMP_WORDS[current_index-1]:-}
    fi
    if [[ $prev == --prefix ]]; then
        if declare -F _filedir >/dev/null; then _filedir -d; else COMPREPLY=( $(compgen -d -- "$cur") ); fi
        return
    fi
    COMPREPLY=( $(compgen -W '--prefix --yes -y --help -h' -- "$cur") )
}

complete -F _mire_up_complete mire-up

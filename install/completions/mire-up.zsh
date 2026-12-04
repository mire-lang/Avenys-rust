#compdef mire-up
# Zsh completion for the Mire quick installer. Linux only.
[[ "$OSTYPE" == linux* ]] || return 0

_arguments \
  '(-h --help)'{-h,--help}'[Show installer help]' \
  '(-y --yes)'{-y,--yes}'[Run without prompts]' \
  '--prefix[Installation prefix]:directory:_files -/'

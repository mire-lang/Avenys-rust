#compdef mire
# Zsh completion for the Mire compiler CLI. Linux only.
[[ "$OSTYPE" == linux* ]] || return 0

local -a commands common
commands=(
  'run:Compile and execute a Mire program'
  'build:Compile a Mire program'
  'debug:Inspect tokens, AST, or IR'
  'test:Run integration tests'
)
if (( CURRENT == 2 )); then
  _describe 'mire command' commands
  return
fi

  common=(
    '(-h --help)'{-h,--help}'[Show help]'
    '--version[Show compiler version]'
    '--debug[Use debug profile]'
    '--release[Use release profile]'
    '(-O --opt-level)'{-O,--opt-level}'[Optimization level]:level:(0 1 2 3 s z)'
    '--lib-dir[Add package search directory]:directory:_files -/'
    '(-o --output)'{-o,--output}'[Output file]:file:_files'
    '--output-dir[Output directory]:directory:_files -/'
    '--cache-dir[Incremental cache directory]:directory:_files -/'
    '--config[Compiler configuration]:file:_files'
    '--target[Target triple]:target:'
    '--cpu[CPU for code generation]:cpu:'
    '--runtime[Runtime tier]:tier:(minimal none)'
    '--artifact[Artifact kind]:kind:(bin static shared)'
    '--bundle[Library bundling mode]:mode:(static static-strict dynamic)'
    '(-L --link)'{-L,--link}'[Ecosystem library]:name-and-path:'
    '(-H --hash)'{-H,--hash}'[Hash of preceding library]:sha256:'
    '--link-dir[Native linker directory]:directory:_files -/'
    '(-l --link-lib)'{-l,--link-lib}'[Native library]:library:'
    '--error-format[Diagnostic format]:format:(human short json json-rendered-ansi sarif)'
    '--color[Color policy]:policy:(auto always never)'
    '(--verbose -v)'{--verbose,-v}'[Verbose output]'
    '--show-warn[Show warning summary]'
    '--position[Show diagnostic positions]'
    '--no-warn[Disable warning category]:category:'
    '-W[Promote warning code to error]:code:'
    '--deny[Deny warning code]:code:'
    '--c-source[Native C source]:file:_files'
    '--c-include[Native include directory]:directory:_files -/'
    '--cflag[Native compiler flag]:flag:'
    '--c-lib[Native library]:library:'
    '--define[Preprocessor definition]:definition:'
    '--security-mode[Security policy]:mode:(open strict)'
    '--extern[Allowed external symbol]:pattern:'
    '--extern-lib[Allowed external library]:library:'
    '--allow-macro[Allowed macro]:name:'
    '--allow-unsafe[Allow unsafe blocks]'
    '--macro[Macro binding]:name-and-path:'
  )
case ${words[2]} in
  test) common+=( '--no-run[Compile without executing]' '--no-categorize[Disable directory test grouping]' '--jobs[Parallel jobs]:count:' '-j[Parallel jobs]:count:' '--log[Write test metrics]' '--lib-dir[Package directory]:directory:_files -/' '--cache-dir[Cache directory]:directory:_files -/' '--show-warn[Show warning summary]' '--sh-warn[Show warning summary]' '--position[Show warning positions]' '--pos[Show warning positions]' '-r[Release test builds]' '-d[Debug test builds]' ) ;;
  debug) common+=( '--tokens[Print lexer tokens]' '-t[Print lexer tokens]' '--ast[Print parsed AST]' '-p[Print parsed AST]' '--ir[Emit IR]' '--run[Run debug binary]' '-r[Run debug binary]' ) ;;
esac
_arguments -s -S $common '*:source or argument:_files'

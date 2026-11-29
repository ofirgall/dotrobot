# fish completion for dots. Load it with: dots completions fish | source
function __dots_complete
    set -l cur (commandline -ct)
    set -l words (commandline -opc) "$cur"
    set -e words[1]
    set -l out (command dots __complete -- $words 2>/dev/null)
    if test "$out[1]" = ":files"
        __fish_complete_path "$cur"
        return
    end
    printf '%s\n' $out
end
complete -c dots -f -a '(__dots_complete)'

#compdef dots
# zsh completion for dots. Load it with: eval "$(dots completions zsh)"
# or save it as `_dots` in a directory on $fpath.
_dots() {
    local -a out
    out=("${(@f)$(command dots __complete -- "${(@)words[2,CURRENT]}" 2>/dev/null)}")
    if [[ "${out[1]}" == ":files" ]]; then
        _files
        return
    fi
    [[ -n "${out[1]}" ]] || return 1
    compadd -Q -- "${out[@]}"
}
if [[ "${funcstack[1]}" == "_dots" ]]; then
    _dots "$@"
else
    compdef _dots dots
fi

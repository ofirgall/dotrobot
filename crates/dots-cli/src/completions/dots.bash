# bash completion for dots. Load it with: eval "$(dots completions bash)"
_dots() {
    local text="${COMP_LINE:0:COMP_POINT}" cur pre out line
    local -a words
    read -ra words <<<"$text"
    [[ "$text" == *[[:space:]] ]] && words+=("")
    [[ ${#words[@]} -gt 0 ]] || return 0
    words=("${words[@]:1}")
    [[ ${#words[@]} -gt 0 ]] || words=("")
    cur="${words[${#words[@]} - 1]}"
    out=$(command dots __complete -- "${words[@]}" 2>/dev/null) || return 0
    COMPREPLY=()
    if [[ "${out%%$'\n'*}" == ":files" ]]; then
        compopt -o filenames 2>/dev/null
        while IFS= read -r line; do COMPREPLY+=("$line"); done < <(compgen -f -- "$cur")
        return 0
    fi
    [[ -n "$out" ]] || return 0
    # bash splits words at ':' and '=', so offer only the part after the last one.
    pre="${cur%"${cur##*[:=]}"}"
    while IFS= read -r line; do COMPREPLY+=("${line#"$pre"}"); done <<<"$out"
}
complete -F _dots dots

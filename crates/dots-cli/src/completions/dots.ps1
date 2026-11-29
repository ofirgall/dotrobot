# PowerShell completion for dots. Load it with: dots completions pwsh | Out-String | Invoke-Expression
Register-ArgumentCompleter -Native -CommandName dots -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)
    $words = @($commandAst.CommandElements | Select-Object -Skip 1 | ForEach-Object { $_.ToString() })
    if ($wordToComplete -eq '') { $words += '""' }
    $out = & dots __complete -- @words 2>$null
    if (-not $out -or $out[0] -eq ':files') { return }
    $out | ForEach-Object {
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }
}

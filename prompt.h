#pragma once
// Runs after the Windows PowerShell profile, only in this process.
// Use single quotes throughout to keep the -Command argument intact.
inline constexpr wchar_t promptCommand[]=LR"ps( -NoExit -Command "function global:music { (& $env:ADHD_EXE --music @args | Out-String).TrimEnd() }
function global:play { music toggle }
function global:skip { music next }
function global:prev { music previous }
function global:np { music status }
function global:prompt {
    $ok = $?
    $esc = [char]27
    $reset = $esc + '[0m'
    $aqua = $esc + '[38;2;82;246;236m'
    $pink = $esc + '[38;2;255;91;173m'
    $purple = $esc + '[38;2;180;146;255m'
    $dim = $esc + '[38;2;133;118;171m'
    $dir = $ExecutionContext.SessionState.Path.CurrentLocation
    $name = $dir.Path
    $branch = ''
    if ($dir.Provider.Name -eq 'FileSystem') {
        $folder = [IO.DirectoryInfo]::new($dir.ProviderPath)
        $name = $folder.Name
        if ($folder.FullName -eq $HOME) { $name = '~' }
        try {
            $repo = $folder
            while ($repo) {
                $dot = [IO.Path]::Combine($repo.FullName,'.git')
                if ([IO.File]::Exists($dot)) {
                    $ref = [IO.File]::ReadLines($dot) | Select-Object -First 1
                    if ($ref -notlike 'gitdir: *') { break }
                    $dot = [IO.Path]::Combine($repo.FullName,$ref.Substring(8))
                }
                $head = [IO.Path]::Combine($dot,'HEAD')
                if ([IO.File]::Exists($head)) {
                    $branch = ([IO.File]::ReadLines($head) | Select-Object -First 1) -replace '^ref: refs/heads/',''
                    if ($branch -match '^[0-9a-f]{40,64}$') { $branch = $branch.Substring(0,8) }
                    if ($repo.FullName -ne $folder.FullName) {
                        $name = $repo.Name + '/' + $folder.FullName.Substring($repo.FullName.Length+1).Replace('\','/')
                    }
                    break
                }
                $repo = $repo.Parent
            }
        } catch { $branch = '' }
    }
    $width = [Math]::Max(16,$Host.UI.RawUI.WindowSize.Width)
    $limit = [Math]::Max(6,[int]($width*.42))
    if ($name.Length -gt $limit) { $name = '…' + $name.Substring($name.Length-$limit+1) }
    if ($branch.Length -gt $limit) { $branch = $branch.Substring(0,$limit-1) + '…' }
    $name = $name -replace '[\x00-\x1f\x7f-\x9f]',''
    $branch = $branch -replace '[\x00-\x1f\x7f-\x9f]',''
    $out = $dim + '╭─' + $pink + [char]0xe0b6 + $esc + '[48;2;255;91;173;38;2;25;15;47m' + [char]0xf0e7 + ' '
    $out += $esc + '[48;2;60;40;95;38;2;255;91;173m' + [char]0xe0b0 + $esc + '[38;2;242;233;255m ' + [char]0xf07c + ' ' + $name + ' '
    $out += $reset + $esc + '[38;2;60;40;95m' + [char]0xe0b4
    $used = $name.Length+12
    if ($branch -and $used+$branch.Length+6 -lt $width) {
        $out += $aqua + '  ' + [char]0xe0a0 + ' ' + $branch
        $used += $branch.Length+4
    }
    if ($used+12 -lt $width) {
        $out += $dim + '  ·  ' + [char]0xf017 + ' ' + [DateTime]::Now.ToString('HH:mm')
    }
    $out += $reset + [Environment]::NewLine + $dim + '╰─'
    if ($ok) { $out += $aqua + '❯' } else { $out += $pink + '✕' }
    return $out + $reset + ' '
}")ps";

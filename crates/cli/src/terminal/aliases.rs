//! Generated from upstream `approval/detection/patterns.py::_PATTERN_KEY_ALIASES` at the pinned
//! revision: each pattern key with the legacy regex-derived keys older allowlists may hold.

pub const ALIASES: &[(&str, &[&str])] = &[
    (
        r####""####,
        &[
            r####""####,
            r####"execute remote script via process substitution"####,
        ],
    ),
    (
        r####"(?:bash|sh|zsh|ksh|dash)\s+<<"####,
        &[
            r####"(?:bash|sh|zsh|ksh|dash)\s+<<"####,
            r####"shell execution via heredoc"####,
        ],
    ),
    (
        r####"(?:curl|wget)"####,
        &[
            r####"(?:curl|wget)"####,
            r####"execute a just-downloaded file"####,
        ],
    ),
    (
        r####"(?:del|erase|rd|rmdir)\s+(?:/[a-z]\s+)*/[sq]"####,
        &[
            r####"(?:del|erase|rd|rmdir)\s+(?:/[a-z]\s+)*/[sq]"####,
            r####"Windows destructive delete (recursive/quiet switch)"####,
        ],
    ),
    (
        r####"(?:docker_host|docker_context|container_host|container_connection)=\S+"####,
        &[
            r####"(?:docker_host|docker_context|container_host|container_connection)=\S+"####,
            r####"docker/podman daemon redirect via environment (DOCKER_HOST/CONTAINER_HOST)"####,
        ],
    ),
    (
        r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:container\s+prune|system\s+(?:prune|reset))"####,
        &[
            r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:container\s+prune|system\s+(?:prune|reset))"####,
            r####"docker/podman container/system prune, podman system reset (deletes stopped containers and unused data)"####,
        ],
    ),
    (
        r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:rm|container\s+(?:rm|remove))"####,
        &[
            r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:rm|container\s+(?:rm|remove))"####,
            r####"docker/podman rm (container destruction)"####,
        ],
    ),
    (
        r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*volume\s+(?:rm|remove|prune)"####,
        &[
            r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*volume\s+(?:rm|remove|prune)"####,
            r####"docker/podman volume rm/prune (volume data destruction)"####,
        ],
    ),
    (
        r####"(?:iex|invoke-expression)\s*\(\s*(?:iwr|invoke-webrequest|invoke-restmethod|irm)"####,
        &[
            r####"(?:iex|invoke-expression)\s*\(\s*(?:iwr|invoke-webrequest|invoke-restmethod|irm)"####,
            r####"execute remote content via Invoke-Expression"####,
        ],
    ),
    (
        r####"(?:iwr|invoke-webrequest|invoke-restmethod|irm|curl|wget)"####,
        &[
            r####"(?:iwr|invoke-webrequest|invoke-restmethod|irm|curl|wget)"####,
            r####"pipe remote content to PowerShell (iwr | iex)"####,
        ],
    ),
    (
        r####"(?:perl|ruby)"####,
        &[
            r####"(?:perl|ruby)"####,
            r####"in-place edit of Hermes config/env (perl/ruby)"####,
            r####"in-place edit of sensitive credential/SSH/shell-rc path (perl/ruby)"####,
        ],
    ),
    (
        r####"(?:powershell|pwsh)(?:\.exe)?"####,
        &[
            r####"(?:powershell|pwsh)(?:\.exe)?"####,
            r####"PowerShell encoded command execution"####,
            r####"Windows PowerShell destructive delete"####,
        ],
    ),
    (
        r####"(?:rg|sort|ag|man)"####,
        &[
            r####"(?:rg|sort|ag|man)"####,
            r####"dynamic shell word may expand to arbitrary program execution flag"####,
        ],
    ),
    (
        r####"(?:set|new)-itemproperty"####,
        &[
            r####"(?:set|new)-itemproperty"####,
            r####"registry value write (Set-ItemProperty / New-ItemProperty)"####,
        ],
    ),
    (
        r####"(?<![\d.])(?:169\.25"####,
        &[
            r####"(?<![\d.])(?:169\.25"####,
            r####"cloud metadata endpoint access (instance credentials)"####,
        ],
    ),
    (
        r####"(?<![\w.])(?:sp|si|n"####,
        &[
            r####"(?<![\w.])(?:sp|si|n"####,
            r####"registry write (sp/ni/Set-Item/New-Item on a registry path)"####,
        ],
    ),
    (
        r####"(base64|base32|base16)\s+(?:-[dD]|--decode)"####,
        &[
            r####"(base64|base32|base16)\s+(?:-[dD]|--decode)"####,
            r####"pipe decoded content to shell (possible command obfuscation)"####,
        ],
    ),
    (
        r####"(cp|mv|install)"####,
        &[
            r####"(cp|mv|install)"####,
            r####"copy/move file into sensitive credential/SSH/shell-rc path"####,
            r####"copy/move file into system config path"####,
            r####"overwrite project env/config file"####,
        ],
    ),
    (
        r####"(curl|wget)"####,
        &[
            r####"(curl|wget)"####,
            r####"pipe remote content to shell"####,
        ],
    ),
    (
        r####"(pkill|killall)"####,
        &[
            r####"(pkill|killall)"####,
            r####"kill hermes/gateway process (self-termination)"####,
        ],
    ),
    (
        r####"(python[23]?|perl|ruby|node)\s+-[ec]\s+"####,
        &[
            r####"(python[23]?|perl|ruby|node)\s+-[ec]\s+"####,
            r####"script execution via -e/-c flag"####,
        ],
    ),
    (
        r####"(python[23]?|perl|ruby|node)\s+<<"####,
        &[
            r####"(python[23]?|perl|ruby|node)\s+<<"####,
            r####"script execution via heredoc"####,
        ],
    ),
    (
        r####".*(&\s*$|&\s*;|"####,
        &[
            r####".*(&\s*$|&\s*;|"####,
            r####"start gateway outside systemd (use 'systemctl --user restart hermes-gateway')"####,
        ],
    ),
    (
        r####":\(\)\s*\{\s*:\s*\|\"####,
        &[r####":\(\)\s*\{\s*:\s*\|\"####, r####"fork bomb"####],
    ),
    (
        r####">>?\s*["\']?(?:(?:(?"####,
        &[
            r####">>?\s*["\']?(?:(?:(?"####,
            r####"overwrite project env/config via redirection"####,
        ],
    ),
    (
        r####">[>|]?\s*["\']?(?:~/"####,
        &[
            r####">[>|]?\s*["\']?(?:~/"####,
            r####"overwrite Hermes session/credential store"####,
        ],
    ),
    (
        r####">\s*(?:/etc/|/privat"####,
        &[
            r####">\s*(?:/etc/|/privat"####,
            r####"overwrite system config"####,
        ],
    ),
    (
        r####">\s*/dev/sd"####,
        &[r####">\s*/dev/sd"####, r####"write to block device"####],
    ),
    (
        r####"DELETE\s+FROM"####,
        &[
            r####"DELETE\s+FROM"####,
            r####"SQL DELETE without WHERE"####,
        ],
    ),
    (
        r####"DROP\s+(TABLE|DATABASE)"####,
        &[r####"DROP\s+(TABLE|DATABASE)"####, r####"SQL DROP"####],
    ),
    (
        r####"PowerShell destructive delete (Remove-Item)"####,
        &[
            r####"PowerShell destructive delete (Remove-Item)"####,
            r####"remove-item"####,
        ],
    ),
    (
        r####"PowerShell destructive delete (alias after pipe)"####,
        &[
            r####"PowerShell destructive delete (alias after pipe)"####,
            r####"|-fo(?:r(?:c(?:e)?)?)?"####,
        ],
    ),
    (
        r####"PowerShell encoded command execution"####,
        &[
            r####"(?:powershell|pwsh)(?:\.exe)?"####,
            r####"PowerShell encoded command execution"####,
        ],
    ),
    (
        r####"SQL DELETE without WHERE"####,
        &[
            r####"DELETE\s+FROM"####,
            r####"SQL DELETE without WHERE"####,
        ],
    ),
    (
        r####"SQL DROP"####,
        &[r####"DROP\s+(TABLE|DATABASE)"####, r####"SQL DROP"####],
    ),
    (
        r####"SQL TRUNCATE"####,
        &[r####"SQL TRUNCATE"####, r####"TRUNCATE\s+(TABLE)?\s*\w"####],
    ),
    (
        r####"TRUNCATE\s+(TABLE)?\s*\w"####,
        &[r####"SQL TRUNCATE"####, r####"TRUNCATE\s+(TABLE)?\s*\w"####],
    ),
    (
        r####"Windows PowerShell destructive delete"####,
        &[
            r####"(?:powershell|pwsh)(?:\.exe)?"####,
            r####"Windows PowerShell destructive delete"####,
        ],
    ),
    (
        r####"Windows PowerShell destructive delete (later in the script)"####,
        &[
            r####"Windows PowerShell destructive delete (later in the script)"####,
            r####"cmd(?:\.exe)?\s+/[ck]\s+[\"']?|(?:^|[;&|({`]|\n(?![^\S\n]*+\n))[^\S\n]*+ssh(?:[^\S\n]+-[^\s;&|]+(?:[^\S\n]+[^\s;&|-][^\s;&|]*)?)*[^\S\n]+[^\s;&|-][^\s;&|]*[^\S\n]+[\"']?)\s*+(?:[^\s;&|\"'(){}\x60]*[\\/])?(?:powershell|pwsh)(?:\.exe)?(?=\s)(?:\s+-\S+)*\s+(?:"[^"\n]*|\'[^\'\n]*)[|;{(]\s*(?:remove-item|rmdir|erase|del|rd|ri|rm)(?![\w-])"####,
        ],
    ),
    (
        r####"Windows cmd destructive delete"####,
        &[
            r####"Windows cmd destructive delete"####,
            r####"cmd(?:\.exe)?\s+/(?:c|k)\s+.*"####,
        ],
    ),
    (
        r####"Windows destructive delete (recursive/quiet switch)"####,
        &[
            r####"(?:del|erase|rd|rmdir)\s+(?:/[a-z]\s+)*/[sq]"####,
            r####"Windows destructive delete (recursive/quiet switch)"####,
        ],
    ),
    (
        r####"[<>]&?\s*/dev/(?:tcp"####,
        &[
            r####"[<>]&?\s*/dev/(?:tcp"####,
            r####"reverse shell via /dev/tcp or /dev/udp redirect"####,
        ],
    ),
    (
        r####"[\u200b\u200c\u200e\"####,
        &[
            r####"[\u200b\u200c\u200e\"####,
            r####"invisible or bidirectional Unicode control character (possible obfuscation)"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:\S*/)?(?:nc|ncat|netcat)(?:\.\w+)?(?=[\s<>]|&>)(?:[^\n;&|#]|(?<!\s)#|(?<=[<>])&|(?<![<>])&(?=>))*\s["\']?(?:(?-i:-[a-zA-Z]*[ec])"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:\S*/)?(?:nc|ncat|netcat)(?:\.\w+)?(?=[\s<>]|&>)(?:[^\n;&|#]|(?<!\s)#|(?<=[<>])&|(?<![<>])&(?=>))*\s["\']?(?:(?-i:-[a-zA-Z]*[ec])"####,
            r####"reverse shell via netcat -e/-c"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:\S*/)?socat(?:\.\w+)?(?=[\s<>]|&>)(?:[^\n;&|#]|(?<!\s)#|(?<=[<>])&|(?<![<>])&(?=>))*"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:\S*/)?socat(?:\.\w+)?(?=[\s<>]|&>)(?:[^\n;&|#]|(?<!\s)#|(?<=[<>])&|(?<![<>])&(?=>))*"####,
            r####"reverse shell via socat EXEC:/SYSTEM:"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:cp|install|rsync)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:cp|install|rsync)"####,
            r####"overwrite Hermes session/credential store"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:rm|unlink|shred|truncate)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:rm|unlink|shred|truncate)"####,
            r####"delete/move/wipe Hermes home or session store"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:source|\.)\s+<\s*\(\s*(curl|wget)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:source|\.)\s+<\s*\(\s*(curl|wget)"####,
            r####"execute remote script via process substitution"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:touch|mkdir)\s(?:[^\n;&|]*\s)?(?:(?<!\s-r\s)(?<!\s--reference\s)|(?<=\s--\s-r\s)|(?<=\s--\s--reference\s))["\']?(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:(?:~|\$home|\$\{home\})/\.ssh|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:touch|mkdir)\s(?:[^\n;&|]*\s)?(?:(?<!\s-r\s)(?<!\s--reference\s)|(?<=\s--\s-r\s)|(?<=\s--\s--reference\s))["\']?(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:(?:~|\$home|\$\{home\})/\.ssh|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
            r####"create a file in a sensitive credential/SSH/shell-rc path"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?>(?:\w++=(?:[^\s'"]++|'[^']*+'|"[^"]*+")*+[ \t]+)*)(?:(?:(?:[a-z]:)?[^\s:]*?/)?(?:ai\.)?hermes(?:\.exe)?"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?>(?:\w++=(?:[^\s'"]++|'[^']*+'|"[^"]*+")*+[ \t]+)*)(?:(?:(?:[a-z]:)?[^\s:]*?/)?(?:ai\.)?hermes(?:\.exe)?"####,
            r####"hermes config set approval settings"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+brew\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|remove|rm)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+brew\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|remove|rm)"####,
            r####"package manager uninstall"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+dd"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+dd"####,
            r####"overwrite Hermes session/credential store"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+dd\s+.*if="####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+dd\s+.*if="####,
            r####"disk copy"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+find\s[^;|&\n]*(?<!\S)-(?:\{[^}\s]*(?:delete|exec(?:dir)?)[^}\s]*\}|(?:del(?:ete?)?|exec(?:dir)?)[*?\[])"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+find\s[^;|&\n]*(?<!\S)-(?:\{[^}\s]*(?:delete|exec(?:dir)?)[^}\s]*\}|(?:del(?:ete?)?|exec(?:dir)?)[*?\[])"####,
            r####"find dynamic shell word may expand to destructive flag"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+ln\s[^\n;&|]*\s["\']?(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:(?:~|\$home|\$\{home\})/\.ssh|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+ln\s[^\n;&|]*\s["\']?(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:(?:~|\$home|\$\{home\})/\.ssh|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
            r####"link a file into a sensitive credential/SSH/shell-rc path"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+mkfs"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+mkfs"####,
            r####"format filesystem"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+mv"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+mv"####,
            r####"delete/move/wipe Hermes home or session store"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+npm\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|unlink|remove|rm|r|un)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+npm\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|unlink|remove|rm|r|un)"####,
            r####"package manager uninstall"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+pip(?:3)?\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*uninstall"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+pip(?:3)?\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*uninstall"####,
            r####"package manager uninstall"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+pnpm\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|remove|rm|un)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+pnpm\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|remove|rm|un)"####,
            r####"package manager uninstall"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+sqlite3"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+sqlite3"####,
            r####"modify Hermes session store via sqlite3"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+tee"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+tee"####,
            r####"overwrite Hermes session/credential store"####,
        ],
    ),
    (
        r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+yarn\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:global\s+)?(?:uninstall|remove)"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+yarn\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:global\s+)?(?:uninstall|remove)"####,
            r####"package manager uninstall"####,
        ],
    ),
    (
        r####"access to Hermes secrets (Windows path)"####,
        &[
            r####"access to Hermes secrets (Windows path)"####,
            r####"appdata[\\/](?:local|roaming)[\\/]hermes[^\n]*\.env"####,
        ],
    ),
    (
        r####"access to SSH keys (Windows path)"####,
        &[
            r####"access to SSH keys (Windows path)"####,
            r####"users[\\/][^\\/\s]+[\\/]\.ssh"####,
        ],
    ),
    (
        r####"appdata[\\/](?:local|roaming)[\\/]hermes[^\n]*\.env"####,
        &[
            r####"access to Hermes secrets (Windows path)"####,
            r####"appdata[\\/](?:local|roaming)[\\/]hermes[^\n]*\.env"####,
        ],
    ),
    (
        r####"bcdedit"####,
        &[
            r####"bcdedit"####,
            r####"modify boot configuration (bcdedit /set)"####,
        ],
    ),
    (
        r####"chmod +x followed by immediate execution"####,
        &[
            r####"chmod +x followed by immediate execution"####,
            r####"chmod\s+\+x"####,
        ],
    ),
    (
        r####"chmod\s+(-[^\s]*\s+)*(777|666|o\+[rwx]*w|a\+[rwx]*w)"####,
        &[
            r####"chmod\s+(-[^\s]*\s+)*(777|666|o\+[rwx]*w|a\+[rwx]*w)"####,
            r####"world/other-writable permissions"####,
        ],
    ),
    (
        r####"chmod\s+--recursive"####,
        &[
            r####"chmod\s+--recursive"####,
            r####"recursive world/other-writable (long flag)"####,
        ],
    ),
    (
        r####"chmod\s+\+x"####,
        &[
            r####"chmod +x followed by immediate execution"####,
            r####"chmod\s+\+x"####,
        ],
    ),
    (
        r####"chown\s+(-[^\s]*)?R\s+root"####,
        &[
            r####"chown\s+(-[^\s]*)?R\s+root"####,
            r####"recursive chown to root"####,
        ],
    ),
    (
        r####"chown\s+--recur[a-z]*"####,
        &[
            r####"chown\s+--recur[a-z]*"####,
            r####"recursive chown to root (long flag)"####,
        ],
    ),
    (
        r####"cipher\s+/w"####,
        &[
            r####"cipher\s+/w"####,
            r####"wipe free space (cipher /w)"####,
        ],
    ),
    (
        r####"clear-disk"####,
        &[r####"clear-disk"####, r####"wipe disk (Clear-Disk)"####],
    ),
    (
        r####"cloud metadata endpoint access (instance credentials)"####,
        &[
            r####"(?<![\d.])(?:169\.25"####,
            r####"cloud metadata endpoint access (instance credentials)"####,
        ],
    ),
    (
        r####"cmd(?:\.exe)?\s+/(?:c|k)\s+.*"####,
        &[
            r####"Windows cmd destructive delete"####,
            r####"cmd(?:\.exe)?\s+/(?:c|k)\s+.*"####,
        ],
    ),
    (
        r####"cmd(?:\.exe)?\s+/[ck]\s+[\"']?|(?:^|[;&|({`]|\n(?![^\S\n]*+\n))[^\S\n]*+ssh(?:[^\S\n]+-[^\s;&|]+(?:[^\S\n]+[^\s;&|-][^\s;&|]*)?)*[^\S\n]+[^\s;&|-][^\s;&|]*[^\S\n]+[\"']?)\s*+(?:[^\s;&|\"'(){}\x60]*[\\/])?(?:powershell|pwsh)(?:\.exe)?(?=\s)(?:\s+-\S+)*\s+(?:"[^"\n]*|\'[^\'\n]*)[|;{(]\s*(?:remove-item|rmdir|erase|del|rd|ri|rm)(?![\w-])"####,
        &[
            r####"Windows PowerShell destructive delete (later in the script)"####,
            r####"cmd(?:\.exe)?\s+/[ck]\s+[\"']?|(?:^|[;&|({`]|\n(?![^\S\n]*+\n))[^\S\n]*+ssh(?:[^\S\n]+-[^\s;&|]+(?:[^\S\n]+[^\s;&|-][^\s;&|]*)?)*[^\S\n]+[^\s;&|-][^\s;&|]*[^\S\n]+[\"']?)\s*+(?:[^\s;&|\"'(){}\x60]*[\\/])?(?:powershell|pwsh)(?:\.exe)?(?=\s)(?:\s+-\S+)*\s+(?:"[^"\n]*|\'[^\'\n]*)[|;{(]\s*(?:remove-item|rmdir|erase|del|rd|ri|rm)(?![\w-])"####,
        ],
    ),
    (
        r####"copy/move file into sensitive credential/SSH/shell-rc path"####,
        &[
            r####"(cp|mv|install)"####,
            r####"copy/move file into sensitive credential/SSH/shell-rc path"####,
        ],
    ),
    (
        r####"copy/move file into system config path"####,
        &[
            r####"(cp|mv|install)"####,
            r####"copy/move file into system config path"####,
        ],
    ),
    (
        r####"create a file in a sensitive credential/SSH/shell-rc path"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:touch|mkdir)\s(?:[^\n;&|]*\s)?(?:(?<!\s-r\s)(?<!\s--reference\s)|(?<=\s--\s-r\s)|(?<=\s--\s--reference\s))["\']?(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:(?:~|\$home|\$\{home\})/\.ssh|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
            r####"create a file in a sensitive credential/SSH/shell-rc path"####,
        ],
    ),
    (
        r####"delete backups (wbadmin)"####,
        &[r####"delete backups (wbadmin)"####, r####"wbadmin"####],
    ),
    (
        r####"delete in root path"####,
        &[
            r####"delete in root path"####,
            r####"rm\s+(-[^\s]*\s+)*/"####,
            r####"rm\s+(-[^\s]*\s+)*["\']?(?:[a-z]:)?/"####,
        ],
    ),
    (
        r####"delete volume shadow copies (vssadmin)"####,
        &[
            r####"delete volume shadow copies (vssadmin)"####,
            r####"vssadmin"####,
        ],
    ),
    (
        r####"delete volume shadow copies (wmic)"####,
        &[
            r####"delete volume shadow copies (wmic)"####,
            r####"wmic shadowcopy dele"####,
        ],
    ),
    (
        r####"delete/move/wipe Hermes home or session store"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:rm|unlink|shred|truncate)"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+mv"####,
            r####"delete/move/wipe Hermes home or session store"####,
        ],
    ),
    (
        r####"disk copy"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+dd\s+.*if="####,
            r####"disk copy"####,
        ],
    ),
    (
        r####"disk partitioning (diskpart)"####,
        &[r####"disk partitioning (diskpart)"####, r####"diskpart"####],
    ),
    (
        r####"diskpart"####,
        &[r####"disk partitioning (diskpart)"####, r####"diskpart"####],
    ),
    (
        r####"docker compose restart/stop/kill/down (container lifecycle)"####,
        &[
            r####"docker compose restart/stop/kill/down (container lifecycle)"####,
            r####"docker(?:-compose|\s+compose)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(restart|stop|kill|down)"####,
        ],
    ),
    (
        r####"docker compose rm (container destruction)"####,
        &[
            r####"docker compose rm (container destruction)"####,
            r####"docker(?:-compose|\s+compose)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*rm"####,
        ],
    ),
    (
        r####"docker context use (switches default daemon for future commands)"####,
        &[
            r####"docker context use (switches default daemon for future commands)"####,
            r####"docker\s+context\s+use"####,
        ],
    ),
    (
        r####"docker restart/stop/kill (container lifecycle)"####,
        &[
            r####"docker restart/stop/kill (container lifecycle)"####,
            r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:container\s+)?(restart|stop|kill)"####,
        ],
    ),
    (
        r####"docker with daemon redirect (--context: alternate daemon)"####,
        &[
            r####"docker with daemon redirect (--context: alternate daemon)"####,
            r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-c|--context)[=\s]+\S+"####,
        ],
    ),
    (
        r####"docker with remote daemon redirect (-H/--host)"####,
        &[
            r####"docker with remote daemon redirect (-H/--host)"####,
            r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-h|--host)[=\s]+\S+"####,
        ],
    ),
    (
        r####"docker(?:-compose|\s+compose)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(restart|stop|kill|down)"####,
        &[
            r####"docker compose restart/stop/kill/down (container lifecycle)"####,
            r####"docker(?:-compose|\s+compose)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(restart|stop|kill|down)"####,
        ],
    ),
    (
        r####"docker(?:-compose|\s+compose)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*rm"####,
        &[
            r####"docker compose rm (container destruction)"####,
            r####"docker(?:-compose|\s+compose)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*rm"####,
        ],
    ),
    (
        r####"docker/podman container/system prune, podman system reset (deletes stopped containers and unused data)"####,
        &[
            r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:container\s+prune|system\s+(?:prune|reset))"####,
            r####"docker/podman container/system prune, podman system reset (deletes stopped containers and unused data)"####,
        ],
    ),
    (
        r####"docker/podman daemon redirect via environment (DOCKER_HOST/CONTAINER_HOST)"####,
        &[
            r####"(?:docker_host|docker_context|container_host|container_connection)=\S+"####,
            r####"docker/podman daemon redirect via environment (DOCKER_HOST/CONTAINER_HOST)"####,
        ],
    ),
    (
        r####"docker/podman rm (container destruction)"####,
        &[
            r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:rm|container\s+(?:rm|remove))"####,
            r####"docker/podman rm (container destruction)"####,
        ],
    ),
    (
        r####"docker/podman volume rm/prune (volume data destruction)"####,
        &[
            r####"(?:docker|podman)\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*volume\s+(?:rm|remove|prune)"####,
            r####"docker/podman volume rm/prune (volume data destruction)"####,
        ],
    ),
    (
        r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-c|--context)[=\s]+\S+"####,
        &[
            r####"docker with daemon redirect (--context: alternate daemon)"####,
            r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-c|--context)[=\s]+\S+"####,
        ],
    ),
    (
        r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-h|--host)[=\s]+\S+"####,
        &[
            r####"docker with remote daemon redirect (-H/--host)"####,
            r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-h|--host)[=\s]+\S+"####,
        ],
    ),
    (
        r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:container\s+)?(restart|stop|kill)"####,
        &[
            r####"docker restart/stop/kill (container lifecycle)"####,
            r####"docker\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:container\s+)?(restart|stop|kill)"####,
        ],
    ),
    (
        r####"docker\s+context\s+use"####,
        &[
            r####"docker context use (switches default daemon for future commands)"####,
            r####"docker\s+context\s+use"####,
        ],
    ),
    (
        r####"dynamic shell word may expand to arbitrary program execution flag"####,
        &[
            r####"(?:rg|sort|ag|man)"####,
            r####"dynamic shell word may expand to arbitrary program execution flag"####,
        ],
    ),
    (
        r####"echo"####,
        &[
            r####"echo"####,
            r####"pipe tr-transformed output to shell (possible command obfuscation)"####,
        ],
    ),
    (
        r####"eval"####,
        &[
            r####"eval"####,
            r####"execute remote content via command substitution"####,
        ],
    ),
    (
        r####"execute a just-downloaded file"####,
        &[
            r####"(?:curl|wget)"####,
            r####"execute a just-downloaded file"####,
        ],
    ),
    (
        r####"execute remote content via Invoke-Expression"####,
        &[
            r####"(?:iex|invoke-expression)\s*\(\s*(?:iwr|invoke-webrequest|invoke-restmethod|irm)"####,
            r####"execute remote content via Invoke-Expression"####,
        ],
    ),
    (
        r####"execute remote content via command substitution"####,
        &[
            r####"eval"####,
            r####"execute remote content via command substitution"####,
        ],
    ),
    (
        r####"execute remote script via process substitution"####,
        &[
            r####""####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:source|\.)\s+<\s*\(\s*(curl|wget)"####,
            r####"execute remote script via process substitution"####,
        ],
    ),
    (
        r####"find"####,
        &[
            r####"find"####,
            r####"find -delete"####,
            r####"find -exec/-execdir rm"####,
        ],
    ),
    (
        r####"find -delete"####,
        &[r####"find"####, r####"find -delete"####],
    ),
    (
        r####"find -exec/-execdir rm"####,
        &[r####"find"####, r####"find -exec/-execdir rm"####],
    ),
    (
        r####"find dynamic shell word may expand to destructive flag"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+find\s[^;|&\n]*(?<!\S)-(?:\{[^}\s]*(?:delete|exec(?:dir)?)[^}\s]*\}|(?:del(?:ete?)?|exec(?:dir)?)[*?\[])"####,
            r####"find dynamic shell word may expand to destructive flag"####,
        ],
    ),
    (
        r####"force kill processes"####,
        &[r####"force kill processes"####, r####"pkill\s+-9"####],
    ),
    (
        r####"force kill processes (Stop-Process -Force)"####,
        &[
            r####"force kill processes (Stop-Process -Force)"####,
            r####"stop-process"####,
        ],
    ),
    (
        r####"force kill processes (killall -KILL)"####,
        &[
            r####"force kill processes (killall -KILL)"####,
            r####"killall\s+(-[^\s]*\s+)*-(9|KILL|SIGKILL)"####,
        ],
    ),
    (
        r####"force kill processes (killall -s KILL)"####,
        &[
            r####"force kill processes (killall -s KILL)"####,
            r####"killall\s+(-[^\s]*\s+)*-s\s+(KILL|SIGKILL|9)"####,
        ],
    ),
    (
        r####"force kill processes (taskkill /F)"####,
        &[
            r####"force kill processes (taskkill /F)"####,
            r####"taskkill"####,
        ],
    ),
    (
        r####"force stop service (Stop-Service -Force)"####,
        &[
            r####"force stop service (Stop-Service -Force)"####,
            r####"stop-service"####,
        ],
    ),
    (
        r####"fork bomb"####,
        &[r####":\(\)\s*\{\s*:\s*\|\"####, r####"fork bomb"####],
    ),
    (
        r####"format drive (format.com)"####,
        &[
            r####"format drive (format.com)"####,
            r####"format(?:\.com)?\s+[a-z]:"####,
        ],
    ),
    (
        r####"format filesystem"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+mkfs"####,
            r####"format filesystem"####,
        ],
    ),
    (
        r####"format filesystem (Format-Volume)"####,
        &[
            r####"format filesystem (Format-Volume)"####,
            r####"format-volume"####,
        ],
    ),
    (
        r####"format(?:\.com)?\s+[a-z]:"####,
        &[
            r####"format drive (format.com)"####,
            r####"format(?:\.com)?\s+[a-z]:"####,
        ],
    ),
    (
        r####"format-volume"####,
        &[
            r####"format filesystem (Format-Volume)"####,
            r####"format-volume"####,
        ],
    ),
    (
        r####"git branch force delete"####,
        &[
            r####"git branch force delete"####,
            r####"git\s+branch\s+(?-i:-D)"####,
            r####"git\s+branch\s+-D"####,
        ],
    ),
    (
        r####"git branch force delete (long flags)"####,
        &[
            r####"git branch force delete (long flags)"####,
            r####"git\s+branch"####,
        ],
    ),
    (
        r####"git branch force delete (long flags, force-first)"####,
        &[
            r####"git branch force delete (long flags, force-first)"####,
            r####"git\s+branch"####,
        ],
    ),
    (
        r####"git clean with force (deletes untracked files)"####,
        &[
            r####"git clean with force (deletes untracked files)"####,
            r####"git\s+clean\s+-[^\s]*f"####,
        ],
    ),
    (
        r####"git force push (rewrites remote history)"####,
        &[
            r####"git force push (rewrites remote history)"####,
            r####"git\s+push"####,
        ],
    ),
    (
        r####"git force push short flag (rewrites remote history)"####,
        &[
            r####"git force push short flag (rewrites remote history)"####,
            r####"git\s+push"####,
        ],
    ),
    (
        r####"git reset --hard (destroys uncommitted changes)"####,
        &[
            r####"git reset --hard (destroys uncommitted changes)"####,
            r####"git\s+reset\s+--h(?:a(?:r(?:d)?)?)?"####,
            r####"git\s+reset\s+--hard"####,
        ],
    ),
    (
        r####"git\s+branch"####,
        &[
            r####"git branch force delete (long flags)"####,
            r####"git branch force delete (long flags, force-first)"####,
            r####"git\s+branch"####,
        ],
    ),
    (
        r####"git\s+branch\s+(?-i:-D)"####,
        &[
            r####"git branch force delete"####,
            r####"git\s+branch\s+(?-i:-D)"####,
        ],
    ),
    (
        r####"git\s+branch\s+-D"####,
        &[r####"git branch force delete"####],
    ),
    (
        r####"git\s+clean\s+-[^\s]*f"####,
        &[
            r####"git clean with force (deletes untracked files)"####,
            r####"git\s+clean\s+-[^\s]*f"####,
        ],
    ),
    (
        r####"git\s+push"####,
        &[
            r####"git force push (rewrites remote history)"####,
            r####"git force push short flag (rewrites remote history)"####,
            r####"git\s+push"####,
        ],
    ),
    (
        r####"git\s+reset\s+--h(?:a(?:r(?:d)?)?)?"####,
        &[
            r####"git reset --hard (destroys uncommitted changes)"####,
            r####"git\s+reset\s+--h(?:a(?:r(?:d)?)?)?"####,
        ],
    ),
    (
        r####"git\s+reset\s+--hard"####,
        &[r####"git reset --hard (destroys uncommitted changes)"####],
    ),
    (
        r####"grant Everyone access (icacls)"####,
        &[r####"grant Everyone access (icacls)"####, r####"icacls"####],
    ),
    (
        r####"hermes config set approval settings"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?>(?:\w++=(?:[^\s'"]++|'[^']*+'|"[^"]*+")*+[ \t]+)*)(?:(?:(?:[a-z]:)?[^\s:]*?/)?(?:ai\.)?hermes(?:\.exe)?"####,
            r####"hermes config set approval settings"####,
        ],
    ),
    (
        r####"hermes update (restarts gateway, kills running agents)"####,
        &[
            r####"hermes update (restarts gateway, kills running agents)"####,
            r####"hermes\s+update"####,
        ],
    ),
    (
        r####"hermes\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*gateway\s+(stop|restart)"####,
        &[
            r####"hermes\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*gateway\s+(stop|restart)"####,
            r####"stop/restart hermes gateway (kills running agents)"####,
        ],
    ),
    (
        r####"hermes\s+update"####,
        &[
            r####"hermes update (restarts gateway, kills running agents)"####,
            r####"hermes\s+update"####,
        ],
    ),
    (
        r####"icacls"####,
        &[
            r####"grant Everyone access (icacls)"####,
            r####"icacls"####,
            r####"reset ACLs recursively (icacls /reset)"####,
        ],
    ),
    (
        r####"in-place edit of Hermes config/env"####,
        &[
            r####"in-place edit of Hermes config/env"####,
            r####"sed\s+-[^\s]*i.*(?:(?:~\/\.hermes/|(?:\$home|\$\{home\})/\.hermes/|(?:\$hermes_home|\$\{hermes_home\})/)(?:profiles/[^/\s"\'`]+/)?config\.yaml"####,
        ],
    ),
    (
        r####"in-place edit of Hermes config/env (long flag)"####,
        &[
            r####"in-place edit of Hermes config/env (long flag)"####,
            r####"sed\s+--in-place"####,
        ],
    ),
    (
        r####"in-place edit of Hermes config/env (perl/ruby)"####,
        &[
            r####"(?:perl|ruby)"####,
            r####"in-place edit of Hermes config/env (perl/ruby)"####,
        ],
    ),
    (
        r####"in-place edit of sensitive credential/SSH/shell-rc path"####,
        &[
            r####"in-place edit of sensitive credential/SSH/shell-rc path"####,
            r####"sed\s+-[^\s]*i.*(?:(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
        ],
    ),
    (
        r####"in-place edit of sensitive credential/SSH/shell-rc path (long flag)"####,
        &[
            r####"in-place edit of sensitive credential/SSH/shell-rc path (long flag)"####,
            r####"sed\s+--in-place"####,
        ],
    ),
    (
        r####"in-place edit of sensitive credential/SSH/shell-rc path (perl/ruby)"####,
        &[
            r####"(?:perl|ruby)"####,
            r####"in-place edit of sensitive credential/SSH/shell-rc path (perl/ruby)"####,
        ],
    ),
    (
        r####"in-place edit of system config"####,
        &[
            r####"in-place edit of system config"####,
            r####"sed\s+-[^\s]*i.*\s(?:/etc/|/private/(?:etc|var|tmp|home)/)"####,
        ],
    ),
    (
        r####"in-place edit of system config (long flag)"####,
        &[
            r####"in-place edit of system config (long flag)"####,
            r####"sed\s+--in-place"####,
        ],
    ),
    (
        r####"invisible or bidirectional Unicode control character (possible obfuscation)"####,
        &[
            r####"[\u200b\u200c\u200e\"####,
            r####"invisible or bidirectional Unicode control character (possible obfuscation)"####,
        ],
    ),
    (
        r####"kill"####,
        &[
            r####"kill"####,
            r####"kill process via backtick pgrep/pidof expansion (self-termination)"####,
            r####"kill process via pgrep/pidof expansion (self-termination)"####,
        ],
    ),
    (
        r####"kill all processes"####,
        &[r####"kill all processes"####, r####"kill\s+-9\s+-1"####],
    ),
    (
        r####"kill hermes/gateway process (self-termination)"####,
        &[
            r####"(pkill|killall)"####,
            r####"kill hermes/gateway process (self-termination)"####,
        ],
    ),
    (
        r####"kill process via backtick pgrep/pidof expansion (self-termination)"####,
        &[
            r####"kill"####,
            r####"kill process via backtick pgrep/pidof expansion (self-termination)"####,
        ],
    ),
    (
        r####"kill process via pgrep/pidof expansion (self-termination)"####,
        &[
            r####"kill"####,
            r####"kill process via pgrep/pidof expansion (self-termination)"####,
        ],
    ),
    (
        r####"kill processes by regex (killall -r)"####,
        &[
            r####"kill processes by regex (killall -r)"####,
            r####"killall\s+(-[^\s]*\s+)*-r"####,
        ],
    ),
    (
        r####"kill\s+-9\s+-1"####,
        &[r####"kill all processes"####, r####"kill\s+-9\s+-1"####],
    ),
    (
        r####"killall\s+(-[^\s]*\s+)*-(9|KILL|SIGKILL)"####,
        &[
            r####"force kill processes (killall -KILL)"####,
            r####"killall\s+(-[^\s]*\s+)*-(9|KILL|SIGKILL)"####,
        ],
    ),
    (
        r####"killall\s+(-[^\s]*\s+)*-r"####,
        &[
            r####"kill processes by regex (killall -r)"####,
            r####"killall\s+(-[^\s]*\s+)*-r"####,
        ],
    ),
    (
        r####"killall\s+(-[^\s]*\s+)*-s\s+(KILL|SIGKILL|9)"####,
        &[
            r####"force kill processes (killall -s KILL)"####,
            r####"killall\s+(-[^\s]*\s+)*-s\s+(KILL|SIGKILL|9)"####,
        ],
    ),
    (
        r####"launchctl\s+(?:stop|kickstart|bootout|unload|kill|disable|remove)"####,
        &[
            r####"launchctl\s+(?:stop|kickstart|bootout|unload|kill|disable|remove)"####,
            r####"stop/restart hermes launchd service (kills running agents)"####,
        ],
    ),
    (
        r####"link a file into a sensitive credential/SSH/shell-rc path"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+ln\s[^\n;&|]*\s["\']?(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:(?:~|\$home|\$\{home\})/\.ssh|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
            r####"link a file into a sensitive credential/SSH/shell-rc path"####,
        ],
    ),
    (
        r####"modify Hermes session store via sqlite3"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+sqlite3"####,
            r####"modify Hermes session store via sqlite3"####,
        ],
    ),
    (
        r####"modify boot configuration (bcdedit /set)"####,
        &[
            r####"bcdedit"####,
            r####"modify boot configuration (bcdedit /set)"####,
        ],
    ),
    (
        r####"nohup"####,
        &[
            r####"nohup"####,
            r####"start gateway outside systemd (use 'systemctl --user restart hermes-gateway')"####,
        ],
    ),
    (
        r####"openssl"####,
        &[
            r####"openssl"####,
            r####"pipe openssl-decoded content to shell (possible command obfuscation)"####,
        ],
    ),
    (
        r####"overwrite Hermes session/credential store"####,
        &[
            r####">[>|]?\s*["\']?(?:~/"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:cp|install|rsync)"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+dd"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+tee"####,
            r####"overwrite Hermes session/credential store"####,
        ],
    ),
    (
        r####"overwrite project env/config file"####,
        &[
            r####"(cp|mv|install)"####,
            r####"overwrite project env/config file"####,
        ],
    ),
    (
        r####"overwrite project env/config via redirection"####,
        &[
            r####">>?\s*["\']?(?:(?:(?"####,
            r####"overwrite project env/config via redirection"####,
        ],
    ),
    (
        r####"overwrite project env/config via tee"####,
        &[
            r####"overwrite project env/config via tee"####,
            r####"tee"####,
        ],
    ),
    (
        r####"overwrite system config"####,
        &[
            r####">\s*(?:/etc/|/privat"####,
            r####"overwrite system config"####,
        ],
    ),
    (
        r####"overwrite system file via redirection"####,
        &[
            r####"overwrite system file via redirection"####,
            r####"|(?:~\/\.hermes/|(?:\$home|\$\{home\})/\.hermes/|(?:\$hermes_home|\$\{hermes_home\})/)(?:profiles/[^/\s"\'`]+/)?config\.yaml"####,
        ],
    ),
    (
        r####"overwrite system file via tee"####,
        &[r####"overwrite system file via tee"####, r####"tee"####],
    ),
    (
        r####"package manager uninstall"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+brew\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|remove|rm)"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+npm\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|unlink|remove|rm|r|un)"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+pip(?:3)?\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*uninstall"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+pnpm\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:uninstall|remove|rm|un)"####,
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+yarn\s+(?:-[^\s]+(?:\s+[^-\s][^\s]*)?\s+)*(?:global\s+)?(?:uninstall|remove)"####,
            r####"package manager uninstall"####,
        ],
    ),
    (
        r####"pipe a credential file into a curl/wget upload (possible exfiltration)"####,
        &[
            r####"pipe a credential file into a curl/wget upload (possible exfiltration)"####,
            r####"|(?:~|\$home|\$\{home\})/\.(?:netrc|pgpass|npmrc|pypirc)"####,
        ],
    ),
    (
        r####"pipe decoded content to shell (possible command obfuscation)"####,
        &[
            r####"(base64|base32|base16)\s+(?:-[dD]|--decode)"####,
            r####"pipe decoded content to shell (possible command obfuscation)"####,
        ],
    ),
    (
        r####"pipe openssl-decoded content to shell (possible command obfuscation)"####,
        &[
            r####"openssl"####,
            r####"pipe openssl-decoded content to shell (possible command obfuscation)"####,
        ],
    ),
    (
        r####"pipe remote content to PowerShell (iwr | iex)"####,
        &[
            r####"(?:iwr|invoke-webrequest|invoke-restmethod|irm|curl|wget)"####,
            r####"pipe remote content to PowerShell (iwr | iex)"####,
        ],
    ),
    (
        r####"pipe remote content to shell"####,
        &[
            r####"(curl|wget)"####,
            r####"pipe remote content to shell"####,
        ],
    ),
    (
        r####"pipe tr-transformed output to shell (possible command obfuscation)"####,
        &[
            r####"echo"####,
            r####"pipe tr-transformed output to shell (possible command obfuscation)"####,
        ],
    ),
    (
        r####"pipe xxd-decoded content to shell (possible command obfuscation)"####,
        &[
            r####"pipe xxd-decoded content to shell (possible command obfuscation)"####,
            r####"xxd\s+-r"####,
        ],
    ),
    (
        r####"pkill\s+-9"####,
        &[r####"force kill processes"####, r####"pkill\s+-9"####],
    ),
    (
        r####"podman remote mode (-r/--remote: remote daemon)"####,
        &[
            r####"podman remote mode (-r/--remote: remote daemon)"####,
            r####"podman\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-r"####,
        ],
    ),
    (
        r####"podman with remote daemon redirect (--url/--connection/--identity)"####,
        &[
            r####"podman with remote daemon redirect (--url/--connection/--identity)"####,
            r####"podman\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:--url|--connection|--identity)[=\s]+\S+"####,
        ],
    ),
    (
        r####"podman\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:--url|--connection|--identity)[=\s]+\S+"####,
        &[
            r####"podman with remote daemon redirect (--url/--connection/--identity)"####,
            r####"podman\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:--url|--connection|--identity)[=\s]+\S+"####,
        ],
    ),
    (
        r####"podman\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-r"####,
        &[
            r####"podman remote mode (-r/--remote: remote daemon)"####,
            r####"podman\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*(?:-r"####,
        ],
    ),
    (
        r####"recursive chown to root"####,
        &[
            r####"chown\s+(-[^\s]*)?R\s+root"####,
            r####"recursive chown to root"####,
        ],
    ),
    (
        r####"recursive chown to root (long flag)"####,
        &[
            r####"chown\s+--recur[a-z]*"####,
            r####"recursive chown to root (long flag)"####,
        ],
    ),
    (
        r####"recursive delete"####,
        &[r####"recursive delete"####, r####"rm\s+-[^\s]*r"####],
    ),
    (
        r####"recursive delete (flags after operands)"####,
        &[
            r####"recursive delete (flags after operands)"####,
            r####"rm\s+(?!--(?:\s|$))(?:(?!\s--(?:\s|$))[^\n"\';|&])*\s(?:-[a-z]*r[a-z]*"####,
        ],
    ),
    (
        r####"recursive delete (long flag)"####,
        &[
            r####"recursive delete (long flag)"####,
            r####"rm\s+--recursive"####,
        ],
    ),
    (
        r####"recursive world/other-writable (long flag)"####,
        &[
            r####"chmod\s+--recursive"####,
            r####"recursive world/other-writable (long flag)"####,
        ],
    ),
    (
        r####"reg(?:\.exe)?\s+(?:add|import|copy|restore|load|unload)"####,
        &[
            r####"reg(?:\.exe)?\s+(?:add|import|copy|restore|load|unload)"####,
            r####"registry write (reg add/import/copy/restore/load/unload)"####,
        ],
    ),
    (
        r####"reg(?:\.exe)?\s+delete"####,
        &[
            r####"reg(?:\.exe)?\s+delete"####,
            r####"registry delete (reg delete)"####,
        ],
    ),
    (
        r####"regedit(?:\.exe)?\s+[/-]s"####,
        &[
            r####"regedit(?:\.exe)?\s+[/-]s"####,
            r####"registry write (regedit /s silent .reg import)"####,
        ],
    ),
    (
        r####"registry delete (reg delete)"####,
        &[
            r####"reg(?:\.exe)?\s+delete"####,
            r####"registry delete (reg delete)"####,
        ],
    ),
    (
        r####"registry value delete (Remove-ItemProperty -Force)"####,
        &[
            r####"registry value delete (Remove-ItemProperty -Force)"####,
            r####"remove-itemproperty"####,
        ],
    ),
    (
        r####"registry value write (Set-ItemProperty / New-ItemProperty)"####,
        &[
            r####"(?:set|new)-itemproperty"####,
            r####"registry value write (Set-ItemProperty / New-ItemProperty)"####,
        ],
    ),
    (
        r####"registry write (reg add/import/copy/restore/load/unload)"####,
        &[
            r####"reg(?:\.exe)?\s+(?:add|import|copy|restore|load|unload)"####,
            r####"registry write (reg add/import/copy/restore/load/unload)"####,
        ],
    ),
    (
        r####"registry write (regedit /s silent .reg import)"####,
        &[
            r####"regedit(?:\.exe)?\s+[/-]s"####,
            r####"registry write (regedit /s silent .reg import)"####,
        ],
    ),
    (
        r####"registry write (setx persistent environment variable)"####,
        &[
            r####"registry write (setx persistent environment variable)"####,
            r####"setx(?:\.exe)?\s+[^\s;&|]"####,
        ],
    ),
    (
        r####"registry write (sp/ni/Set-Item/New-Item on a registry path)"####,
        &[
            r####"(?<![\w.])(?:sp|si|n"####,
            r####"registry write (sp/ni/Set-Item/New-Item on a registry path)"####,
        ],
    ),
    (
        r####"remove-item"####,
        &[
            r####"PowerShell destructive delete (Remove-Item)"####,
            r####"remove-item"####,
        ],
    ),
    (
        r####"remove-itemproperty"####,
        &[
            r####"registry value delete (Remove-ItemProperty -Force)"####,
            r####"remove-itemproperty"####,
        ],
    ),
    (
        r####"reset ACLs recursively (icacls /reset)"####,
        &[
            r####"icacls"####,
            r####"reset ACLs recursively (icacls /reset)"####,
        ],
    ),
    (
        r####"reverse shell via /dev/tcp or /dev/udp redirect"####,
        &[
            r####"[<>]&?\s*/dev/(?:tcp"####,
            r####"reverse shell via /dev/tcp or /dev/udp redirect"####,
        ],
    ),
    (
        r####"reverse shell via netcat -e/-c"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:\S*/)?(?:nc|ncat|netcat)(?:\.\w+)?(?=[\s<>]|&>)(?:[^\n;&|#]|(?<!\s)#|(?<=[<>])&|(?<![<>])&(?=>))*\s["\']?(?:(?-i:-[a-zA-Z]*[ec])"####,
            r####"reverse shell via netcat -e/-c"####,
        ],
    ),
    (
        r####"reverse shell via socat EXEC:/SYSTEM:"####,
        &[
            r####"\s++)?+(?:/?+(?:[^\s/)=<>]++/)*+)?+(?:\S*/)?socat(?:\.\w+)?(?=[\s<>]|&>)(?:[^\n;&|#]|(?<!\s)#|(?<=[<>])&|(?<![<>])&(?=>))*"####,
            r####"reverse shell via socat EXEC:/SYSTEM:"####,
        ],
    ),
    (
        r####"rm\s+(-[^\s]*\s+)*/"####,
        &[r####"delete in root path"####],
    ),
    (
        r####"rm\s+(-[^\s]*\s+)*["\']?(?:[a-z]:)?/"####,
        &[
            r####"delete in root path"####,
            r####"rm\s+(-[^\s]*\s+)*["\']?(?:[a-z]:)?/"####,
        ],
    ),
    (
        r####"rm\s+(?!--(?:\s|$))(?:(?!\s--(?:\s|$))[^\n"\';|&])*\s(?:-[a-z]*r[a-z]*"####,
        &[
            r####"recursive delete (flags after operands)"####,
            r####"rm\s+(?!--(?:\s|$))(?:(?!\s--(?:\s|$))[^\n"\';|&])*\s(?:-[a-z]*r[a-z]*"####,
        ],
    ),
    (
        r####"rm\s+--recursive"####,
        &[
            r####"recursive delete (long flag)"####,
            r####"rm\s+--recursive"####,
        ],
    ),
    (
        r####"rm\s+-[^\s]*r"####,
        &[r####"recursive delete"####, r####"rm\s+-[^\s]*r"####],
    ),
    (
        r####"sc(?:\.exe)?\s+(?:stop|delete)"####,
        &[
            r####"sc(?:\.exe)?\s+(?:stop|delete)"####,
            r####"stop/delete service (sc)"####,
        ],
    ),
    (
        r####"script execution via -e/-c flag"####,
        &[
            r####"(python[23]?|perl|ruby|node)\s+-[ec]\s+"####,
            r####"script execution via -e/-c flag"####,
        ],
    ),
    (
        r####"script execution via heredoc"####,
        &[
            r####"(python[23]?|perl|ruby|node)\s+<<"####,
            r####"script execution via heredoc"####,
        ],
    ),
    (
        r####"sed\s+--in-place"####,
        &[
            r####"in-place edit of Hermes config/env (long flag)"####,
            r####"in-place edit of sensitive credential/SSH/shell-rc path (long flag)"####,
            r####"in-place edit of system config (long flag)"####,
            r####"sed\s+--in-place"####,
        ],
    ),
    (
        r####"sed\s+-[^\s]*i.*(?:(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
        &[
            r####"in-place edit of sensitive credential/SSH/shell-rc path"####,
            r####"sed\s+-[^\s]*i.*(?:(?:(?:~|\$home|\$\{home\})/\.ssh(?:/|$)|(?:~|\$home|\$\{home\})/(?:\.bashrc|\.zshrc|\.profile|\.bash_profile|\.zprofile)"####,
        ],
    ),
    (
        r####"sed\s+-[^\s]*i.*(?:(?:~\/\.hermes/|(?:\$home|\$\{home\})/\.hermes/|(?:\$hermes_home|\$\{hermes_home\})/)(?:profiles/[^/\s"\'`]+/)?config\.yaml"####,
        &[
            r####"in-place edit of Hermes config/env"####,
            r####"sed\s+-[^\s]*i.*(?:(?:~\/\.hermes/|(?:\$home|\$\{home\})/\.hermes/|(?:\$hermes_home|\$\{hermes_home\})/)(?:profiles/[^/\s"\'`]+/)?config\.yaml"####,
        ],
    ),
    (
        r####"sed\s+-[^\s]*i.*\s(?:/etc/|/private/(?:etc|var|tmp|home)/)"####,
        &[
            r####"in-place edit of system config"####,
            r####"sed\s+-[^\s]*i.*\s(?:/etc/|/private/(?:etc|var|tmp|home)/)"####,
        ],
    ),
    (
        r####"setx(?:\.exe)?\s+[^\s;&|]"####,
        &[
            r####"registry write (setx persistent environment variable)"####,
            r####"setx(?:\.exe)?\s+[^\s;&|]"####,
        ],
    ),
    (
        r####"shell execution via heredoc"####,
        &[
            r####"(?:bash|sh|zsh|ksh|dash)\s+<<"####,
            r####"shell execution via heredoc"####,
        ],
    ),
    (
        r####"start gateway outside systemd (use 'systemctl --user restart hermes-gateway')"####,
        &[
            r####".*(&\s*$|&\s*;|"####,
            r####"nohup"####,
            r####"start gateway outside systemd (use 'systemctl --user restart hermes-gateway')"####,
        ],
    ),
    (
        r####"stop-process"####,
        &[
            r####"force kill processes (Stop-Process -Force)"####,
            r####"stop-process"####,
        ],
    ),
    (
        r####"stop-service"####,
        &[
            r####"force stop service (Stop-Service -Force)"####,
            r####"stop-service"####,
        ],
    ),
    (
        r####"stop/delete service (sc)"####,
        &[
            r####"sc(?:\.exe)?\s+(?:stop|delete)"####,
            r####"stop/delete service (sc)"####,
        ],
    ),
    (
        r####"stop/restart hermes gateway (kills running agents)"####,
        &[
            r####"hermes\s+(?:-\S++(?:\s++(?!-\S)\S++)?\s++)*gateway\s+(stop|restart)"####,
            r####"stop/restart hermes gateway (kills running agents)"####,
        ],
    ),
    (
        r####"stop/restart hermes launchd service (kills running agents)"####,
        &[
            r####"launchctl\s+(?:stop|kickstart|bootout|unload|kill|disable|remove)"####,
            r####"stop/restart hermes launchd service (kills running agents)"####,
        ],
    ),
    (
        r####"stop/restart system service"####,
        &[
            r####"stop/restart system service"####,
            r####"systemctl\s+(-[^\s]+\s+)*(stop|restart|disable|mask)"####,
        ],
    ),
    (
        r####"sudo"####,
        &[
            r####"sudo"####,
            r####"sudo with combined-flag privilege escalation"####,
            r####"sudo with privilege flag (stdin/askpass/shell/list)"####,
        ],
    ),
    (
        r####"sudo with combined-flag privilege escalation"####,
        &[
            r####"sudo"####,
            r####"sudo with combined-flag privilege escalation"####,
        ],
    ),
    (
        r####"sudo with privilege flag (stdin/askpass/shell/list)"####,
        &[
            r####"sudo"####,
            r####"sudo with privilege flag (stdin/askpass/shell/list)"####,
        ],
    ),
    (
        r####"systemctl\s+(-[^\s]+\s+)*(stop|restart|disable|mask)"####,
        &[
            r####"stop/restart system service"####,
            r####"systemctl\s+(-[^\s]+\s+)*(stop|restart|disable|mask)"####,
        ],
    ),
    (
        r####"taskkill"####,
        &[
            r####"force kill processes (taskkill /F)"####,
            r####"taskkill"####,
        ],
    ),
    (
        r####"tee"####,
        &[
            r####"overwrite project env/config via tee"####,
            r####"overwrite system file via tee"####,
            r####"tee"####,
        ],
    ),
    (
        r####"upload a secret or credential file via curl/wget (possible exfiltration)"####,
        &[
            r####"upload a secret or credential file via curl/wget (possible exfiltration)"####,
            r####"|(?:~|\$home|\$\{home\})/\.(?:netrc|pgpass|npmrc|pypirc)"####,
        ],
    ),
    (
        r####"users[\\/][^\\/\s]+[\\/]\.ssh"####,
        &[
            r####"access to SSH keys (Windows path)"####,
            r####"users[\\/][^\\/\s]+[\\/]\.ssh"####,
        ],
    ),
    (
        r####"vssadmin"####,
        &[
            r####"delete volume shadow copies (vssadmin)"####,
            r####"vssadmin"####,
        ],
    ),
    (
        r####"wbadmin"####,
        &[r####"delete backups (wbadmin)"####, r####"wbadmin"####],
    ),
    (
        r####"wipe disk (Clear-Disk)"####,
        &[r####"clear-disk"####, r####"wipe disk (Clear-Disk)"####],
    ),
    (
        r####"wipe free space (cipher /w)"####,
        &[
            r####"cipher\s+/w"####,
            r####"wipe free space (cipher /w)"####,
        ],
    ),
    (
        r####"wmic shadowcopy dele"####,
        &[
            r####"delete volume shadow copies (wmic)"####,
            r####"wmic shadowcopy dele"####,
        ],
    ),
    (
        r####"world/other-writable permissions"####,
        &[
            r####"chmod\s+(-[^\s]*\s+)*(777|666|o\+[rwx]*w|a\+[rwx]*w)"####,
            r####"world/other-writable permissions"####,
        ],
    ),
    (
        r####"write to block device"####,
        &[r####">\s*/dev/sd"####, r####"write to block device"####],
    ),
    (
        r####"xargs with rm"####,
        &[r####"xargs with rm"####, r####"xargs\s+.*"####],
    ),
    (
        r####"xargs\s+.*"####,
        &[r####"xargs with rm"####, r####"xargs\s+.*"####],
    ),
    (
        r####"xxd\s+-r"####,
        &[
            r####"pipe xxd-decoded content to shell (possible command obfuscation)"####,
            r####"xxd\s+-r"####,
        ],
    ),
    (
        r####"|(?:~\/\.hermes/|(?:\$home|\$\{home\})/\.hermes/|(?:\$hermes_home|\$\{hermes_home\})/)(?:profiles/[^/\s"\'`]+/)?config\.yaml"####,
        &[
            r####"overwrite system file via redirection"####,
            r####"|(?:~\/\.hermes/|(?:\$home|\$\{home\})/\.hermes/|(?:\$hermes_home|\$\{hermes_home\})/)(?:profiles/[^/\s"\'`]+/)?config\.yaml"####,
        ],
    ),
    (
        r####"|(?:~|\$home|\$\{home\})/\.(?:netrc|pgpass|npmrc|pypirc)"####,
        &[
            r####"pipe a credential file into a curl/wget upload (possible exfiltration)"####,
            r####"upload a secret or credential file via curl/wget (possible exfiltration)"####,
            r####"|(?:~|\$home|\$\{home\})/\.(?:netrc|pgpass|npmrc|pypirc)"####,
        ],
    ),
    (
        r####"|-fo(?:r(?:c(?:e)?)?)?"####,
        &[
            r####"PowerShell destructive delete (alias after pipe)"####,
            r####"|-fo(?:r(?:c(?:e)?)?)?"####,
        ],
    ),
];

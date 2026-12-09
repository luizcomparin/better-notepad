# Instala, atualiza ou desinstala o Better Notepad para o usuário atual, sem pedir administrador.
#
#   powershell -ExecutionPolicy Bypass -File instalar.ps1               compila e instala (ou atualiza)
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemCompilar  instala o .exe já compilado
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -Desinstalar
#
# Os dados (abas, rascunhos, imagens coladas) ficam em %LOCALAPPDATA%\BetterNotepad e nunca são
# apagados por este script.

param(
    [switch]$SemCompilar,
    [switch]$Desinstalar,
    # Para testes: instala em outra pasta sem mexer no registro nem no Menu Iniciar.
    [string]$Pasta = (Join-Path $env:LOCALAPPDATA 'Programs\BetterNotepad')
)

$ErrorActionPreference = 'Stop'
$Exe = Join-Path $Pasta 'better-notepad.exe'
$Script = Join-Path $Pasta 'instalar.ps1'
$Atalho = Join-Path ([Environment]::GetFolderPath('Programs')) 'Better Notepad.lnk'
$SoArquivos = $PSBoundParameters.ContainsKey('Pasta')

$Classes = 'HKCU:\Software\Classes'
$Capacidades = 'HKCU:\Software\BetterNotepad'
$Desinstalacao = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BetterNotepad'
$Caminho = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\better-notepad.exe'

# Tipos de arquivo que o app oferece abrir. Ele só entra no "Abrir com": o padrão quem escolhe é o
# usuário, porque o Windows não deixa um programa se impor.
$Tipos = @{
    'BetterNotepad.Texto'    = @{
        Nome     = 'Documento de texto'
        Extensoes = @('.txt', '.log', '.ini', '.cfg', '.conf', '.csv', '.tsv', '.json', '.jsonc', '.xml',
                      '.yaml', '.yml', '.toml', '.env', '.properties', '.bat', '.cmd', '.ps1', '.sh',
                      '.reg', '.sql', '.diff', '.patch', '.gitignore', '.gitattributes', '.editorconfig')
    }
    'BetterNotepad.Markdown' = @{
        Nome     = 'Documento Markdown'
        Extensoes = @('.md', '.markdown')
    }
}

function Write-Passo($texto) { Write-Host "  $texto" }

function Find-Cargo {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($cargo) { return $cargo.Source }
    $local = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (Test-Path $local) { return $local }
    throw 'cargo não encontrado. Instale o Rust (https://rustup.rs) ou use -SemCompilar.'
}

# Apaga cópias antigas deixadas por atualizações com o app aberto. As que ainda estão em uso ficam
# para a próxima vez.
function Remove-Antigos {
    Get-ChildItem $Pasta -Filter 'better-notepad.antigo-*.exe' -ErrorAction SilentlyContinue | ForEach-Object {
        try { Remove-Item $_.FullName -Force -ErrorAction Stop } catch {}
    }
}

function Set-Padrao($chave, $valor) {
    New-Item -Path $chave -Force | Out-Null
    Set-Item -Path $chave -Value $valor
}

function Set-Valor($chave, $nome, $valor, $tipo = 'String') {
    if (-not (Test-Path $chave)) { New-Item -Path $chave -Force | Out-Null }
    New-ItemProperty -Path $chave -Name $nome -Value $valor -PropertyType $tipo -Force | Out-Null
}

function Remove-Chave($chave) {
    if (Test-Path -LiteralPath $chave) { Remove-Item -LiteralPath $chave -Recurse -Force }
}

function Remove-Valor($chave, $nome) {
    if (Test-Path -LiteralPath $chave) { Remove-ItemProperty -LiteralPath $chave -Name $nome -ErrorAction SilentlyContinue }
}

# Avisa o Explorer de que as associações mudaram, para ícones e "Abrir com" se atualizarem já.
function Send-Mudanca {
    if (-not ('BetterNotepad.Shell' -as [type])) {
        Add-Type -Namespace BetterNotepad -Name Shell -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("shell32.dll")]
public static extern void SHChangeNotify(int eventId, uint flags, System.IntPtr item1, System.IntPtr item2);
'@
    }
    [BetterNotepad.Shell]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
}

function Register-App {
    $abrir = "`"$Exe`" `"%1`""
    $icone = "`"$Exe`",0"
    $associacoes = Join-Path $Capacidades 'Capabilities\FileAssociations'

    foreach ($progId in $Tipos.Keys) {
        $tipo = $Tipos[$progId]
        $chave = Join-Path $Classes $progId
        Set-Padrao $chave $tipo.Nome
        Set-Padrao (Join-Path $chave 'DefaultIcon') $icone
        Set-Padrao (Join-Path $chave 'shell\open\command') $abrir
        foreach ($extensao in $tipo.Extensoes) {
            Set-Valor (Join-Path $Classes "$extensao\OpenWithProgids") $progId ''
            Set-Valor $associacoes $extensao $progId
        }
    }

    # "Abrir com > Escolher outro aplicativo" e o nome mostrado nessa lista.
    $aplicacao = Join-Path $Classes 'Applications\better-notepad.exe'
    Set-Valor $aplicacao 'FriendlyAppName' 'Better Notepad'
    Set-Padrao (Join-Path $aplicacao 'DefaultIcon') $icone
    Set-Padrao (Join-Path $aplicacao 'shell\open\command') $abrir
    foreach ($tipo in $Tipos.Values) {
        foreach ($extensao in $tipo.Extensoes) { Set-Valor (Join-Path $aplicacao 'SupportedTypes') $extensao '' }
    }

    # Configurações > Aplicativos > Aplicativos padrão > Better Notepad.
    Set-Valor (Join-Path $Capacidades 'Capabilities') 'ApplicationName' 'Better Notepad'
    Set-Valor (Join-Path $Capacidades 'Capabilities') 'ApplicationDescription' 'Substituto leve do Bloco de Notas, com abas, rascunhos e Markdown.'
    Set-Valor (Join-Path $Capacidades 'Capabilities') 'ApplicationIcon' $icone
    Set-Valor 'HKCU:\Software\RegisteredApplications' 'Better Notepad' 'Software\BetterNotepad\Capabilities'

    # Win+R "better-notepad".
    Set-Padrao $Caminho $Exe

    # Configurações > Aplicativos > Aplicativos instalados.
    $versao = (Select-String -Path (Join-Path $PSScriptRoot 'Cargo.toml') -Pattern '^version = "(.+)"' -ErrorAction SilentlyContinue |
        Select-Object -First 1).Matches.Groups[1].Value
    if (-not $versao) { $versao = (Get-ItemProperty $Desinstalacao -ErrorAction SilentlyContinue).DisplayVersion }
    Set-Valor $Desinstalacao 'DisplayName' 'Better Notepad'
    Set-Valor $Desinstalacao 'DisplayIcon' $icone
    if ($versao) { Set-Valor $Desinstalacao 'DisplayVersion' $versao }
    Set-Valor $Desinstalacao 'InstallLocation' $Pasta
    Set-Valor $Desinstalacao 'UninstallString' "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$Script`" -Desinstalar"
    Set-Valor $Desinstalacao 'NoModify' 1 'DWord'
    Set-Valor $Desinstalacao 'NoRepair' 1 'DWord'
    Set-Valor $Desinstalacao 'EstimatedSize' ([int]((Get-Item $Exe).Length / 1KB)) 'DWord'

    Send-Mudanca
}

function Unregister-App {
    foreach ($progId in $Tipos.Keys) {
        Remove-Chave (Join-Path $Classes $progId)
        foreach ($extensao in $Tipos[$progId].Extensoes) {
            Remove-Valor (Join-Path $Classes "$extensao\OpenWithProgids") $progId
        }
    }
    Remove-Chave (Join-Path $Classes 'Applications\better-notepad.exe')
    Remove-Chave $Capacidades
    Remove-Valor 'HKCU:\Software\RegisteredApplications' 'Better Notepad'
    Remove-Chave $Caminho
    Remove-Chave $Desinstalacao
    Send-Mudanca
}

function New-Atalho {
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($Atalho)
    $link.TargetPath = $Exe
    $link.WorkingDirectory = $Pasta
    $link.Description = 'Better Notepad'
    $link.Save()
}

function Install-App {
    $origem = Join-Path $PSScriptRoot 'target\release\better-notepad.exe'
    if (-not $SemCompilar) {
        Write-Host 'Compilando...'
        $cargo = Find-Cargo
        Push-Location $PSScriptRoot
        try {
            & $cargo build --release
            if ($LASTEXITCODE -ne 0) { throw 'A compilação falhou; nada foi instalado.' }
        } finally { Pop-Location }
    }
    if (-not (Test-Path $origem)) { throw "Não achei $origem. Rode sem -SemCompilar." }

    Write-Host "Instalando em $Pasta"
    New-Item -ItemType Directory -Path $Pasta -Force | Out-Null
    Remove-Antigos
    if (Test-Path $Exe) {
        # Um .exe aberto não pode ser sobrescrito, mas pode ser renomeado: as janelas abertas
        # continuam na versão antiga, e a próxima abertura já usa a nova.
        $antigo = Join-Path $Pasta ("better-notepad.antigo-{0}.exe" -f (Get-Date -Format 'yyyyMMddHHmmss'))
        Move-Item $Exe $antigo
    }
    Copy-Item $origem $Exe
    Remove-Antigos
    # Fica junto do .exe para a desinstalação pelas Configurações do Windows.
    if ($PSCommandPath -ne $Script) { Copy-Item $PSCommandPath $Script -Force }

    if ($SoArquivos) { Write-Host 'Pronto (só os arquivos).'; return }
    Write-Passo 'Atalho no Menu Iniciar'
    New-Atalho
    Write-Passo 'Registro no "Abrir com" e em Aplicativos padrão'
    Register-App
    Write-Host ''
    Write-Host 'Pronto. Para abrir .txt com ele por padrão: clique direito num .txt > Abrir com >'
    Write-Host 'Escolher outro aplicativo > Better Notepad > Sempre. Ou em Configurações > Aplicativos >'
    Write-Host 'Aplicativos padrão > Better Notepad.'
}

function Uninstall-App {
    Write-Host 'Desinstalando...'
    $rodando = Get-Process better-notepad -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith($Pasta, [StringComparison]::OrdinalIgnoreCase) }
    if ($rodando) { throw 'Feche o Better Notepad antes de desinstalar.' }
    if (-not $SoArquivos) {
        Unregister-App
        if (Test-Path $Atalho) { Remove-Item $Atalho -Force }
    }
    Set-Location $env:TEMP
    Remove-Chave $Pasta
    Write-Host "Pronto. Os dados continuam em $(Join-Path $env:LOCALAPPDATA 'BetterNotepad')."
}

if ($Desinstalar) { Uninstall-App } else { Install-App }

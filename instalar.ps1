# Compila o Better Notepad e o instalador, e instala (ou atualiza) para o usuário atual, sem pedir
# administrador. Quem só quer usar o app baixa o BetterNotepad-Setup.exe pronto; este script é para
# quem compila do código.
#
#   powershell -ExecutionPolicy Bypass -File instalar.ps1               compila e instala (ou atualiza)
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemCompilar  usa o .exe já compilado
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SoGerar      só gera o instalador
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -Desinstalar
#
# Com -Teste, tudo vale para a variante de teste do instalador (outro nome, pasta e chaves), que
# não toca na instalação de verdade.
#
# O que é instalado e registrado está em instalador.iss. Os dados (abas, rascunhos, imagens
# coladas) ficam em %LOCALAPPDATA%\BetterNotepad e nunca são apagados.

param(
    [switch]$SemCompilar,
    [switch]$SoGerar,
    [switch]$Desinstalar,
    [switch]$Teste
)

$ErrorActionPreference = 'Stop'
$Chave = if ($Teste) { 'BetterNotepadTeste' } else { 'BetterNotepad' }
$Setup = Join-Path $PSScriptRoot ("target\instalador\BetterNotepad-Setup{0}.exe" -f $(if ($Teste) { '-teste' } else { '' }))
$Desinstalacao = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\${Chave}_is1"

function Find-Programa($nome, $locais, $ajuda) {
    $comando = Get-Command $nome -ErrorAction SilentlyContinue
    if ($comando) { return $comando.Source }
    foreach ($local in $locais) { if ($local -and (Test-Path $local)) { return $local } }
    throw "$nome não encontrado. $ajuda"
}

function Get-Versao {
    $linha = Select-String -Path (Join-Path $PSScriptRoot 'Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1
    return $linha.Matches.Groups[1].Value
}

function New-Instalador {
    if (-not $SemCompilar) {
        Write-Host 'Compilando...'
        $cargo = Find-Programa 'cargo' @(Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe') 'Instale o Rust (https://rustup.rs) ou use -SemCompilar.'
        Push-Location $PSScriptRoot
        try {
            & $cargo build --release
            if ($LASTEXITCODE -ne 0) { throw 'A compilação falhou; nada foi instalado.' }
        } finally { Pop-Location }
    }
    if (-not (Test-Path (Join-Path $PSScriptRoot 'target\release\better-notepad.exe'))) {
        throw 'Não achei target\release\better-notepad.exe. Rode sem -SemCompilar.'
    }

    Write-Host 'Gerando o instalador...'
    $iscc = Find-Programa 'ISCC' @(
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
        (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
    ) 'Instale o Inno Setup 6: winget install JRSoftware.InnoSetup'
    $opcoes = @('/Q', "/DVersao=$(Get-Versao)")
    if ($Teste) { $opcoes += '/DTeste' }
    & $iscc @opcoes (Join-Path $PSScriptRoot 'instalador.iss')
    if ($LASTEXITCODE -ne 0) { throw 'O Inno Setup falhou; nada foi instalado.' }
    Write-Host "  $Setup"
}

function Install-App {
    New-Instalador
    if ($SoGerar) { return }
    Write-Host 'Instalando...'
    # Funciona com o app aberto: o instalador renomeia o .exe em uso, as janelas abertas continuam
    # na versão antiga e a próxima abertura já usa a nova.
    $processo = Start-Process $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
    if ($processo.ExitCode -ne 0) { throw "O instalador terminou com o código $($processo.ExitCode)." }
    Write-Host 'Pronto.'
}

function Uninstall-App {
    $comando = (Get-ItemProperty $Desinstalacao -ErrorAction SilentlyContinue).UninstallString
    if (-not $comando) { throw 'O Better Notepad não está instalado.' }
    Write-Host 'Desinstalando...'
    $processo = Start-Process $comando.Trim('"') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
    if ($processo.ExitCode -ne 0) { throw 'A desinstalação foi cancelada. Feche o Better Notepad e tente de novo.' }
    Write-Host "Pronto. Os dados continuam em $(Join-Path $env:LOCALAPPDATA 'BetterNotepad')."
}

if ($Desinstalar) { Uninstall-App } else { Install-App }

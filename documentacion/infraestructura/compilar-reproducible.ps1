<#
.SYNOPSIS
    Script de compilación reproducible byte a byte para WoDW en Windows (MSVC).
.DESCRIPTION
    Compila el proyecto WoDW aplicando flags deterministas en rustc y el enlazador de MSVC:
    - /Brepro: sustituye marcas de tiempo volátiles PE por un hash determinista.
    - /DEBUG:NONE: elimina el directorio RSDS de depuración y GUID aleatorio.
    - /PDBALTPATH:%_PDB%: elimina rutas locales absolutas al archivo PDB.
    - --remap-path-prefix: normaliza rutas absolutas de desarrollo a /wodw,
      rutas de dependencias en CARGO_HOME a /cargo, RUSTUP_HOME a /rustup y target a /target.
    - CARGO_ENCODED_RUSTFLAGS: pasa argumentos de forma segura evitando problemas con espacios.

    En modo -VerificarDobleCompilacion, exporta el repositorio versionado vía `git archive HEAD`
    a dos directorios independientes dentro de -DirectorioTrabajo (por defecto target/reproducibilidad),
    compila ambos en release y verifica que los hashes SHA-256 de los ejecutables coinciden bit a bit.
    Si se detecta cualquier discrepancia, detiene la ejecución inmediatamente con una excepción terminal (throw).
#>

[CmdletBinding()]
param (
    [Parameter()]
    [ValidateSet("wodw", "wodw-worker", "todos")]
    [string]$Binario = "todos",

    [Parameter()]
    [ValidateSet("release", "debug")]
    [string]$Perfil = "release",

    [Parameter()]
    [string]$DirectorioTrabajo,

    [Parameter()]
    [switch]$VerificarDobleCompilacion,

    [Parameter()]
    [int]$Trabajos = 2
)

$ErrorActionPreference = "Stop"

$CargoBin = if (Get-Command cargo -ErrorAction SilentlyContinue) {
    "cargo"
} elseif (Test-Path "$env:USERPROFILE\.cargo\bin\cargo.exe") {
    "$env:USERPROFILE\.cargo\bin\cargo.exe"
} else {
    "cargo"
}

# Directorio raíz del proyecto (donde reside Cargo.toml)
$RaizProyecto = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path

if (-not $DirectorioTrabajo) {
    $DirectorioTrabajo = Join-Path $RaizProyecto "target\reproducibilidad"
}

$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$RustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE ".rustup" }

Write-Host "=== Compilación Reproducible WoDW (Windows MSVC) ===" -ForegroundColor Cyan
Write-Host "Raíz del proyecto:  $RaizProyecto"
Write-Host "Binario objetivo:   $Binario"
Write-Host "Perfil:             $Perfil"
Write-Host "Hilos paralelos:    $Trabajos"
Write-Host "Directorio trabajo: $DirectorioTrabajo"
Write-Host "CARGO_HOME:         $CargoHome"

function Invocar-Compilacion([string]$RutaFuente, [string]$RutaTarget, [string]$NombreBin, [string]$PerfilComp) {
    Write-Host "`nCompilando $NombreBin en perfil $PerfilComp..." -ForegroundColor Yellow
    Write-Host "  Fuente: $RutaFuente"
    Write-Host "  Target: $RutaTarget"

    $sep = [string][char]0x1F
    $Flags = @(
        "-C", "link-arg=/Brepro",
        "-C", "link-arg=/DEBUG:NONE",
        "-C", "link-arg=/PDBALTPATH:%_PDB%",
        "--remap-path-prefix", "$RutaFuente=/wodw",
        "--remap-path-prefix", "$CargoHome=/cargo",
        "--remap-path-prefix", "$RustupHome=/rustup",
        "--remap-path-prefix", "$RutaTarget=/target"
    )
    $envOriginal = $env:CARGO_ENCODED_RUSTFLAGS
    $env:CARGO_ENCODED_RUSTFLAGS = $Flags -join $sep

    Push-Location $RutaFuente
    try {
        $Argumentos = @("build", "--bin", $NombreBin, "-j", "$Trabajos", "--target-dir", $RutaTarget)
        if ($PerfilComp -eq "release") {
            $Argumentos += "--release"
        }

        & $CargoBin @Argumentos
        if ($LASTEXITCODE -ne 0) {
            throw "Error al compilar $NombreBin en $RutaFuente"
        }

        $Subcarpeta = if ($PerfilComp -eq "release") { "release" } else { "debug" }
        $RutaExe = Join-Path $RutaTarget "$Subcarpeta\$NombreBin.exe"
        if (-not (Test-Path $RutaExe)) {
            throw "No se encontró el ejecutable generado en $RutaExe"
        }

        $Hash = (Get-FileHash -Path $RutaExe -Algorithm SHA256).Hash
        Write-Host "Ejecutable: $RutaExe"
        Write-Host "SHA-256:    $Hash" -ForegroundColor Green
        return @{ Ruta = $RutaExe; Hash = $Hash }
    } finally {
        Pop-Location
        if ($null -ne $envOriginal) {
            $env:CARGO_ENCODED_RUSTFLAGS = $envOriginal
        } else {
            Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
        }
    }
}

function Copiar-ArbolProyecto([string]$Origen, [string]$Destino) {
    if (Test-Path $Destino) {
        Remove-Item -Recurse -Force $Destino -ErrorAction SilentlyContinue
    }
    New-Item -ItemType Directory -Path $Destino -Force | Out-Null

    # Exportar exclusivamente los archivos versionados mediante git archive HEAD
    $tarTemp = Join-Path $DirectorioTrabajo ("arbol_git_" + [System.Guid]::NewGuid().ToString("N") + ".tar")
    git -C $Origen archive --format=tar -o $tarTemp HEAD
    if ($LASTEXITCODE -ne 0) {
        throw "git archive HEAD falló al exportar desde $Origen"
    }

    tar -xf $tarTemp -C $Destino
    Remove-Item $tarTemp -Force -ErrorAction SilentlyContinue
}

try {
    $BinariosACompilar = if ($Binario -eq "todos") { @("wodw-worker", "wodw") } else { @($Binario) }

    if ($VerificarDobleCompilacion) {
        Write-Host "`n--- Iniciando Doble Compilación Independiente desde dos rutas distintas ---" -ForegroundColor Magenta
        
        $DirFuenteA = Join-Path $DirectorioTrabajo "fuente_a"
        $DirFuenteB = Join-Path $DirectorioTrabajo "fuente_b"
        $DirTargetA = Join-Path $DirectorioTrabajo "target_a"
        $DirTargetB = Join-Path $DirectorioTrabajo "target_b"

        New-Item -ItemType Directory -Path $DirectorioTrabajo -Force | Out-Null

        Write-Host "Exportando código fuente versionado (git archive) a dos ubicaciones independientes..." -ForegroundColor Cyan
        Copiar-ArbolProyecto -Origen $RaizProyecto -Destino $DirFuenteA
        Copiar-ArbolProyecto -Origen $RaizProyecto -Destino $DirFuenteB

        # Asegurar archivo .cargo/config.toml local en las fuentes temporales con [env] seguro (evita C:)
        $ConfigCargo = @"
[build]
target-dir = "target"

[env]
TMP = { value = "tmp", relative = true, force = true }
TEMP = { value = "tmp", relative = true, force = true }
TMPDIR = { value = "tmp", relative = true, force = true }
"@
        foreach ($f in @($DirFuenteA, $DirFuenteB)) {
            $dCargo = Join-Path $f ".cargo"
            $dTmp = Join-Path $f "tmp"
            New-Item -ItemType Directory -Path $dCargo -Force | Out-Null
            New-Item -ItemType Directory -Path $dTmp -Force | Out-Null
            Set-Content -Path (Join-Path $dCargo "config.toml") -Value $ConfigCargo -Encoding UTF8
        }

        $Resultados = @{}
        foreach ($b in $BinariosACompilar) {
            Write-Host "`n--- Compilación A: $b ---" -ForegroundColor Cyan
            $ResA = Invocar-Compilacion -RutaFuente $DirFuenteA -RutaTarget $DirTargetA -NombreBin $b -PerfilComp $Perfil

            Write-Host "`n--- Compilación B: $b ---" -ForegroundColor Cyan
            $ResB = Invocar-Compilacion -RutaFuente $DirFuenteB -RutaTarget $DirTargetB -NombreBin $b -PerfilComp $Perfil

            if ($ResA.Hash -ne $ResB.Hash) {
                $msgFallo = "[DISCREPANCIA TERMINAL] Los hashes SHA-256 no coinciden para ${b}:`n  A (" + $ResA.Ruta + "): " + $ResA.Hash + "`n  B (" + $ResB.Ruta + "): " + $ResB.Hash
                throw $msgFallo
            }

            Write-Host "`n[REPRODUCIBILIDAD CONFIRMADA] $b idéntico byte a byte:" -ForegroundColor Green
            Write-Host "  SHA-256: $($ResA.Hash)" -ForegroundColor Green
            $Resultados[$b] = $ResA.Hash
        }

        Write-Host "`n=== RESUMEN DE REPRODUCIBILIDAD (Doble Compilación) ===" -ForegroundColor Green
        foreach ($k in $Resultados.Keys) {
            Write-Host "  $k`: $($Resultados[$k])" -ForegroundColor Green
        }
    } else {
        $TargetDir = Join-Path $DirectorioTrabajo "target_repro"
        foreach ($b in $BinariosACompilar) {
            $null = Invocar-Compilacion -RutaFuente $RaizProyecto -RutaTarget $TargetDir -NombreBin $b -PerfilComp $Perfil
        }
    }
} finally {
    Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
}

<#
.SYNOPSIS
Install, remove, start, stop or inspect a Lynxer program as a Windows service.

.DESCRIPTION
Optional complement to lynxer-task.ps1. A scheduled task runs a foreground
console program at logon/boot; a Service Control Manager service runs it in
the background with automatic restart. Service control needs elevation, so run
this script from an elevated PowerShell. The script is deliberately explicit:
it never guesses the interpreter or the working directory.

.EXAMPLE
.\lynxer-service.ps1 install -Script C:\apps\server.lynx -Name LynxerServer

.EXAMPLE
.\lynxer-service.ps1 start -Name LynxerServer

.EXAMPLE
.\lynxer-service.ps1 status -Name LynxerServer

.EXAMPLE
.\lynxer-service.ps1 uninstall -Name LynxerServer
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet('install', 'uninstall', 'start', 'stop', 'restart', 'status')]
    [string]$Action,

    [string]$Name = 'LynxerService',

    [string]$Script,

    [string]$DisplayName,

    [string]$Description = 'Lynxer program running as a Windows service',

    [string]$Lynxer,

    [string]$WorkingDirectory,

    [string[]]$Arguments = @()
)

$ErrorActionPreference = 'Stop'

function Resolve-Lynxer {
    if ($Lynxer) {
        if (-not (Test-Path -LiteralPath $Lynxer -PathType Leaf)) {
            throw "Lynxer executable not found: $Lynxer"
        }
        return (Resolve-Path -LiteralPath $Lynxer).Path
    }
    $command = Get-Command lynxer.exe -ErrorAction SilentlyContinue
    if (-not $command) { $command = Get-Command lynxer -ErrorAction SilentlyContinue }
    if (-not $command) {
        throw 'lynxer was not found on PATH; pass -Lynxer <path>.'
    }
    return $command.Source
}

function Assert-Admin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Service operations need an elevated PowerShell (Run as Administrator).'
    }
}

switch ($Action) {
    'install' {
        Assert-Admin
        if (-not $Script) { throw 'install requires -Script <file.lynx>.' }
        if (-not (Test-Path -LiteralPath $Script -PathType Leaf)) {
            throw "Script not found: $Script"
        }
        if (Get-Service -Name $Name -ErrorAction SilentlyContinue) {
            throw "Service '$Name' already exists; uninstall it first."
        }
        $exe = Resolve-Lynxer
        $scriptPath = (Resolve-Path -LiteralPath $Script).Path
        $dir = if ($WorkingDirectory) { $WorkingDirectory } else { Split-Path -Parent $scriptPath }
        $args = @($scriptPath) + $Arguments
        $quoted = '"' + $exe + '" ' + (($args | ForEach-Object { '"' + $_ + '"' }) -join ' ')
        New-Service -Name $Name -DisplayName ($DisplayName ? $DisplayName : $Name) `
            -BinaryPathName $quoted -Description $Description `
            -WorkingDirectory $dir -StartupType Automatic | Out-Null
        Write-Host "Installed service '$Name' -> $quoted"
    }
    'uninstall' {
        Assert-Admin
        $service = Get-Service -Name $Name -ErrorAction SilentlyContinue
        if (-not $service) { throw "Service '$Name' not found." }
        if ($service.Status -ne 'Stopped') { Stop-Service -Name $Name -Force }
        sc.exe delete $Name | Out-Null
        Write-Host "Removed service '$Name'"
    }
    { @('start','stop','restart') -contains $Action } {
        Assert-Admin
        switch ($Action) {
            'start'   { Start-Service -Name $Name }
            'stop'    { Stop-Service -Name $Name -Force }
            'restart' { Restart-Service -Name $Name -Force }
        }
        (Get-Service -Name $Name | Format-List Name, Status, DisplayName | Out-String).Trim()
    }
    'status' {
        $service = Get-Service -Name $Name -ErrorAction SilentlyContinue
        if (-not $service) {
            Write-Host "Service '$Name' not installed"
            exit 1
        }
        (Get-CimInstance Win32_Service -Filter "Name='$Name'" |
            Select-Object Name, DisplayName, State, StartMode, PathName, StartName |
            Format-List | Out-String).Trim()
    }
}

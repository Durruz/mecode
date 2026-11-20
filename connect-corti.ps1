[CmdletBinding()]
param(
    [switch]$CheckOnly
)

$ErrorActionPreference = 'Stop'
$baseUrl = 'https://ai.eu.corti.app/v1'
$model = 'corti-s1'

if (-not $CheckOnly -and -not (Get-Command hermes -ErrorAction SilentlyContinue)) {
    throw 'Hermes CLI is not on PATH. Run this from a terminal where hermes is available.'
}

$secureKey = Read-Host 'Paste your new Corti Models API key' -AsSecureString
$previousKey = $env:CORTI_MODELS_API_KEY

try {
    $key = [pscredential]::new('corti', $secureKey).GetNetworkCredential().Password.Trim()
    if (-not $key -or $key -match '\s' -or $key -match '^CORTI_[A-Z_]+=') {
        throw 'Enter only the Corti Models API key, as a single line.'
    }

    try {
        $catalog = Invoke-RestMethod -Uri "$baseUrl/models" `
            -Headers @{ Authorization = "Bearer $key" } `
            -UseBasicParsing -MaximumRedirection 0 -TimeoutSec 20
    }
    catch {
        if ($_.Exception.Response) {
            $status = [int]$_.Exception.Response.StatusCode
            throw "Corti returned HTTP $status for GET /v1/models. Hermes settings were not changed."
        }
        throw 'Could not reach the Corti model catalog. Hermes settings were not changed.'
    }

    if ($model -notin $catalog.data.id) {
        throw "Corti accepted the request, but $model is not in the model catalog for this key."
    }

    Write-Host "Corti accepted the key and lists $model."
    if ($CheckOnly) {
        return
    }

    $provider = '{base_url: ' + $baseUrl + ', key_env: CORTI_MODELS_API_KEY, models: [' + $model + '], discover_models: false}'
    & hermes config set providers.corti $provider
    if ($LASTEXITCODE -ne 0) {
        throw "Hermes could not save the Corti provider (exit $LASTEXITCODE)."
    }

    $env:CORTI_MODELS_API_KEY = $key
    & hermes chat --provider custom:corti --model $model
    if ($LASTEXITCODE -ne 0) {
        throw "Hermes chat exited with code $LASTEXITCODE."
    }
}
finally {
    $env:CORTI_MODELS_API_KEY = $previousKey
    $key = $null
    $secureKey.Dispose()
}

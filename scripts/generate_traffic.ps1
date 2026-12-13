param(
    [string]$BaseUrl = "http://localhost:8080"
)

Write-Host "Checking CanaryFlag health..."
Invoke-RestMethod -Uri "$BaseUrl/health" -Method Get | ConvertTo-Json -Compress

Write-Host "Creating new canary flag..."
$newFlag = @{
    key = "new_pricing_banner"
    description = "Canary pricing banner rollout"
    enabled = $true
    rollout_percentage = 40
    allowed_users = @("maksut", "reviewer")
} | ConvertTo-Json
Invoke-RestMethod -Uri "$BaseUrl/flags" -Method Post -ContentType "application/json" -Body $newFlag | ConvertTo-Json -Compress

Write-Host "Listing all flags..."
Invoke-RestMethod -Uri "$BaseUrl/flags" -Method Get | Out-Null

Write-Host "Sending 30 normal canary evaluation requests..."
$flags = @("canary_checkout_v2", "ai_search_beta", "dark_mode_ui", "new_pricing_banner")
for ($i = 1; $i -le 30; $i++) {
    $flagKey = $flags[$i % $flags.Count]
    $payload = @{ flag_key = $flagKey; user_id = "user-$i" } | ConvertTo-Json
    Invoke-RestMethod -Uri "$BaseUrl/evaluate" -Method Post -ContentType "application/json" -Body $payload | Out-Null
}

Write-Host "Triggering warning logs (400 validation & 404 not found)..."
$badRollout = @{ key = "invalid_rollout"; enabled = $true; rollout_percentage = 150 } | ConvertTo-Json
try { Invoke-RestMethod -Uri "$BaseUrl/flags" -Method Post -ContentType "application/json" -Body $badRollout } catch {}

$missingFlag = @{ flag_key = "nonexistent_flag"; user_id = "user-99" } | ConvertTo-Json
try { Invoke-RestMethod -Uri "$BaseUrl/evaluate" -Method Post -ContentType "application/json" -Body $missingFlag } catch {}

try { Invoke-RestMethod -Uri "$BaseUrl/flags/nonexistent_flag" -Method Delete } catch {}

Write-Host "Triggering error logs (500 simulated fault)..."
$faultPayload = @{ flag_key = "canary_checkout_v2"; user_id = "trigger-error" } | ConvertTo-Json
for ($e = 1; $e -le 5; $e++) {
    try { Invoke-RestMethod -Uri "$BaseUrl/evaluate" -Method Post -ContentType "application/json" -Body $faultPayload } catch {}
}

Write-Host "Traffic generation completed."

local wezterm = require 'wezterm'
local config = wezterm.config_builder()

config.default_cursor_style = 'BlinkingBar'
config.cursor_blink_ease_out = 'Ease'
config.mouse_bindings = {
  {
    event = { Down = { streak = 1, button = 'Right' } },
    mods = 'NONE',
    action = wezterm.action_callback(function(window, pane)
      local sel_text = window:get_selection_text_for_pane(pane)
      if sel_text ~= nil and #sel_text > 0 then
        window:perform_action(wezterm.action.CopyTo 'Clipboard', pane)
        window:perform_action(wezterm.action.ClearSelection, pane)
      else
        window:perform_action(wezterm.action.PasteFrom 'Clipboard', pane)
      end
    end),
  },
}
config.font = wezterm.font('OpenMono Nerd')
config.color_scheme = 'Orca Silk'
config.default_prog = { 'D:\\Tools\\PowerShell\\7\\pwsh.exe', '-NoLogo', '-NoExit', '-Command', '$d = $env:WEZTERM_EXECUTABLE_DIR; if (-not $d) { $d = Split-Path -Parent $env:WEZTERM_EXECUTABLE }; $sd = Join-Path $d \'starship\'; if (Test-Path (Join-Path $sd \'starship.exe\')) { $env:STARSHIP_CONFIG = Join-Path $sd \'starship.toml\'; $env:STARSHIP_CACHE = Join-Path $sd \'starship-cache\'; Invoke-Expression (& (Join-Path $sd \'starship.exe\') init powershell | Out-String) }; $__orca_prompt = (Get-Item function:prompt).ScriptBlock; function global:prompt { if ($PWD.Provider.Name -eq \'FileSystem\' -and $PWD.Drive) { $e = [char]27; $b = [char]7; Write-Host -NoNewline "$e]7;$(([uri]$PWD.ProviderPath).AbsoluteUri)$b" }; & $__orca_prompt }' }
config.keys = { { key='v', mods='SHIFT|CTRL', action=wezterm.action.PasteFrom('Clipboard') }, { key='v', mods='CTRL', action=wezterm.action.PasteFrom('Clipboard') }, { key='p', mods='ALT', action=wezterm.action.ToggleFullScreen }, { key='Enter', mods='ALT', action=wezterm.action.DisableDefaultAssignment }, { key='RightArrow', mods='ALT', action=wezterm.action.SplitHorizontal({domain='CurrentPaneDomain',elevate=false,set_environment_variables={}}) } }
config.ssh_domains = {
  { name='FedoraWS45', remote_address='192.168.0.189', multiplexing='None', username='sb', ssh_option={ identityfile='D:\\Users\\Anran\\Documents\\SSH\\Fedora-ws45\\id_ed25519' }, default_prog={'sh','-c','cd ~/myprojects; exec $SHELL'}, sftp_command='D:\\Program Files (x86)\\WinSCP\\WinSCP.exe' },
  { name='MSI', remote_address='192.168.0.164', multiplexing='None', username='sb', ssh_option={ identityfile='D:\\Users\\Anran\\Documents\\SSH\\MSI\\id_ed25519' }, default_prog={'sh','-c','cd ~/myprojects/AQIM; exec $SHELL'}, sftp_command='D:\\Program Files (x86)\\WinSCP\\WinSCP.exe' },
  { name='OCI2', remote_address='161.153.5.16', multiplexing='None', username='ubuntu', ssh_option={ identityfile='D:\\Users\\Anran\\Documents\\OCI_Key\\161.153.5.16-2026-04-12.key' }, default_prog={'sh','-c','cd ~; exec $SHELL'}, sftp_command='D:\\Program Files (x86)\\WinSCP\\WinSCP.exe' },
}
config.launch_menu = {
  { label='新CMD窗口', args={'cmd.exe'}, domain='DefaultDomain' },
  { label='新PowerShell 7窗口', args={'D:\\Tools\\PowerShell\\7\\pwsh.exe', '-NoLogo', '-NoExit', '-Command', '$d = $env:WEZTERM_EXECUTABLE_DIR; if (-not $d) { $d = Split-Path -Parent $env:WEZTERM_EXECUTABLE }; $sd = Join-Path $d \'starship\\\'; $env:STARSHIP_CONFIG = Join-Path $sd \'starship.toml\'; $env:STARSHIP_CACHE = Join-Path $sd \'starship-cache\'; Invoke-Expression (& (Join-Path $sd \'starship.exe\') init powershell | Out-String); $__orca_prompt = (Get-Item function:prompt).ScriptBlock; function global:prompt { if ($PWD.Provider.Name -eq \'FileSystem\' -and $PWD.Drive) { $e = [char]27; $b = [char]7; Write-Host -NoNewline "$e]7;$(([uri]$PWD.ProviderPath).AbsoluteUri)$b" }; & $__orca_prompt }'}, domain='DefaultDomain' },
  { label='新管理员CMD窗口', args={'cmd.exe'}, elevate=true },
  { label='新管理员PowerShell 7窗口', args={'D:\\Tools\\PowerShell\\7\\pwsh.exe', '-NoLogo', '-NoExit', '-Command', '$d = $env:WEZTERM_EXECUTABLE_DIR; if (-not $d) { $d = Split-Path -Parent $env:WEZTERM_EXECUTABLE }; $sd = Join-Path $d \'starship\\\'; $env:STARSHIP_CONFIG = Join-Path $sd \'starship.toml\'; $env:STARSHIP_CACHE = Join-Path $sd \'starship-cache\'; Invoke-Expression (& (Join-Path $sd \'starship.exe\') init powershell | Out-String); $__orca_prompt = (Get-Item function:prompt).ScriptBlock; function global:prompt { if ($PWD.Provider.Name -eq \'FileSystem\' -and $PWD.Drive) { $e = [char]27; $b = [char]7; Write-Host -NoNewline "$e]7;$(([uri]$PWD.ProviderPath).AbsoluteUri)$b" }; & $__orca_prompt }'}, elevate=true },
  { label='SSH连接（FedoraWS45）', domain={ DomainName='FedoraWS45' } },
  { label='SSH连接（MSI）', domain={ DomainName='MSI' } },
  { label='SSH连接（OCI2）', domain={ DomainName='OCI2' } },
}
config.tab_button_commands = {
  { label='nano传信', command='nano ~/桌面/inof.txt' },
}
wezterm.on('format-tab-title', function(tab, tabs, panes, config, hover, tab_max_width)
  local title = tab.tab_title
  if #title == 0 then
    title = tab.active_pane.title
  end
  local pane = tab.active_pane
  if pane and pane.is_elevated then
    title = '(管理员)' .. title
  end
  if #title == 0 then
    title = '终端'
  end
  -- orca:tab-colors
  if tab.is_active then
    local palette = {
      { bg = '#EBD9B6', fg = '#2D2B32' },
      { bg = '#62C5BE', fg = '#2D2B32' },
      { bg = '#467EA7', fg = '#EBD9B6' },
      { bg = '#DD694E', fg = '#2D2B32' },
      { bg = '#48444B', fg = '#EBD9B6' },
    }
    local c = palette[(tab.tab_id % #palette) + 1]
    return {
      { Background = { Color = c.bg } },
      { Foreground = { Color = c.fg } },
      { Text = ' ' .. title .. ' ' },
    }
  end
  return {
    { Text = title },
  }
end)
return config

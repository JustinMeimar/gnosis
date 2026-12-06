-- A fastfetch for the vault: shaded pixel art beside vault statistics.

local LOGO = {
  "    ...    ",
  "  ..   ..  ",
  " .  :::  . ",
  ".  :#@#:  .",
  " .  :::  . ",
  "  ..   ..  ",
  "    ...    ",
}
local SHADES = { ["."] = 0.25, [":"] = 0.5, ["#"] = 1, ["@"] = 0 }

local function pixels(row)
  local spans = {}
  for cell in row:gmatch(".") do
    spans[#spans + 1] = SHADES[cell] and { text = "  ", shade = SHADES[cell] } or "  "
  end
  return spans
end

local function stats(g)
  local notes, words, links, tags, other = 0, 0, 0, 0, 0
  local folders = {}
  for _, path in ipairs(g.files.list()) do
    folders[path:match("^(.*)/") or "."] = true
    if path:match("%.md$") then
      local body = g.files.read(path)
      notes = notes + 1
      words = words + select(2, body:gsub("%S+", ""))
      links = links + select(2, body:gsub("%[%[", ""))
      tags = tags + select(2, body:gsub("%f[%w#]#%a[%w_/-]*", ""))
    else
      other = other + 1
    end
  end
  local count = 0
  for _ in pairs(folders) do
    count = count + 1
  end
  local enabled, total = 0, 0
  for _, plugin in ipairs(g.plugins.list()) do
    total = total + 1
    enabled = enabled + (plugin.state ~= "disabled" and 1 or 0)
  end
  return {
    { "notes", notes },
    { "words", words },
    { "links", links },
    { "tags", tags },
    { "files", ("%d in %d folders"):format(notes + other, count) },
    { "plugins", ("%d of %d on"):format(enabled, total) },
    { "date", os.date("%a %d %b, day %j") },
  }
end

return {
  widget = function(g)
    local lines, facts = {}, stats(g)
    for i, row in ipairs(LOGO) do
      local line = pixels(row)
      local stat = facts[i]
      if stat then
        line[#line + 1] = "  "
        line[#line + 1] = { text = ("%-8s"):format(stat[1]), style = "dim" }
        line[#line + 1] = tostring(stat[2])
      end
      lines[i] = line
    end
    return { title = "fetch", lines = lines }
  end,
}

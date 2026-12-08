-- A fastfetch for the vault: half-block pixel art beside vault statistics.

local PALETTE = {
  a = "#181818",
  b = "#f8f8f8",
  c = "#a8d8b8",
  d = "#282828",
  e = "#482808",
  f = "#d8d8d8",
  g = "#5868a8",
  h = "#381808",
  i = "#98b898",
  j = "#080808",
  k = "#c8b8a8",
  l = "#585858",
}
local PIXELS = {
  "      eeeeeee       ",
  "     eeeeeeeee      ",
  " ccaeeeeeeeeeee aca ",
  " iiiihheeeeeehccaaa ",
  "  abbbhheeehhcfbbb  ",
  " fbbbbbachhcabbbbbb ",
  "abbbbbbbccccfbbbbaba",
  "fbabbbbbccccfbbbbbbb",
  "faabbbbbccccfbbbbbbb",
  "abbbbbbbclacfbbbbbbb",
  " fbbbbbcikkkifbbbbb ",
  " cffbbccaaaacifbbba ",
  " ccccccccaacccccccc ",
  " cccccccccccccccccc ",
  " ccccaaaaaddddccccc ",
  "aaaaaaaaaaddddddddc ",
  "aaaaaaaaaaddddddddd ",
  "aaaaaaaggjgggdddddd ",
  "aaaaaaagjjjjgdddddd ",
  "aaaaaaaggggggdddddd ",
  "aaaaaaaaaaddddddddd ",
  "aaaaaaaaaaddddddddd ",
}

local function cell(top, bottom)
  if top and bottom then
    return { text = "▀", fg = top, bg = bottom }
  elseif top or bottom then
    return { text = top and "▀" or "▄", fg = top or bottom }
  end
  return " "
end

local function pixels(upper, lower)
  local spans = {}
  for x = 1, #upper do
    spans[x] = cell(PALETTE[upper:sub(x, x)], PALETTE[lower:sub(x, x)])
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
    local rows = (#PIXELS + 1) // 2
    local offset = (rows - #facts) // 2
    for i = 1, rows do
      local line = pixels(PIXELS[2 * i - 1], PIXELS[2 * i] or "")
      local stat = facts[i - offset]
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

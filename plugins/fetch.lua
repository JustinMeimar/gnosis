-- A fastfetch for the vault: a gopher beside vault statistics.

local GOPHER = { text = "ʕ◔ϖ◔ʔ", fg = "#a8d8b8" }
local BLANK = (" "):rep(utf8.len(GOPHER.text))

local function stats(ctx)
  local notes, words, links, tags, other = 0, 0, 0, 0, 0
  local folders = {}
  for _, path in ipairs(ctx.list()) do
    folders[path:match("^(.*)/") or "."] = true
    if path:match("%.md$") then
      local body = ctx.read(path)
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
  return {
    { "notes", notes },
    { "words", words },
    { "links", links },
    { "tags", tags },
    { "files", ("%d in %d folders"):format(notes + other, count) },
    { "date", os.date("%a %d %b, day %j") },
  }
end

return {
  widget = function(ctx)
    local lines, facts = {}, stats(ctx)
    local middle = (#facts + 1) // 2
    for i, stat in ipairs(facts) do
      lines[i] = {
        i == middle and GOPHER or BLANK,
        "  ",
        { text = ("%-8s"):format(stat[1]), style = "dim" },
        tostring(stat[2]),
      }
    end
    return { title = "fetch", lines = lines }
  end,
}

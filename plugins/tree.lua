-- Browses the vault one folder at a time, like netrw: enter opens a file or
-- descends into a folder, - goes up, n makes a new file here, o opens the current folder.

local config = ...

local function fit(text)
  if utf8.len(text) <= config.width then
    return text
  end
  return text:sub(1, utf8.offset(text, config.width) - 1) .. "…"
end

local function here(ctx)
  return ctx.load("dir") or ""
end

local function listing(ctx, dir)
  local dirs, files = {}, {}
  for _, path in ipairs(ctx.list()) do
    if path:sub(1, #dir) == dir then
      local rest = path:sub(#dir + 1)
      local sub = rest:match("^([^/]+)/")
      if sub then
        dirs[sub] = true
      else
        files[#files + 1] = path
      end
    end
  end
  local names = {}
  for name in pairs(dirs) do
    names[#names + 1] = name
  end
  table.sort(names)
  return names, files
end

local function up(ctx)
  ctx.save("dir", here(ctx):match("^(.*/)[^/]+/$"))
end

local function new(ctx)
  local dir = here(ctx)
  local name = ctx.ask(("new file in %s"):format(dir == "" and "vault root" or dir))
  if name == "" then
    return
  end
  local path = dir .. (name:find("%.[^/]*$") and name or name .. ".md")
  if not ctx.stat(path) then
    ctx.write(path, "")
  end
  ctx.open(path)
end

return {
  commands = {
    new = new,
    up = up,
    dir = function(ctx)
      local dir = here(ctx)
      ctx.open(dir ~= "" and dir or nil)
    end,
  },

  activate = function(ctx, value)
    if value == "../" then
      up(ctx)
    elseif value and value:sub(-1) == "/" then
      ctx.save("dir", value)
    elseif value then
      ctx.open(value)
    end
  end,

  widget = function(ctx)
    local dir = here(ctx)
    local dirs, files = listing(ctx, dir)
    local lines = {}
    if dir ~= "" then
      lines[1] = { text = "../", value = "../", style = "dim" }
    end
    for _, name in ipairs(dirs) do
      lines[#lines + 1] = { text = fit(name .. "/"), value = dir .. name .. "/" }
    end
    for _, path in ipairs(files) do
      lines[#lines + 1] = { text = fit(path:sub(#dir + 1)), value = path }
    end
    if #lines == 0 then
      lines[1] = { text = "empty · n to add", style = "dim" }
    end
    return { title = fit("files · " .. (dir == "" and "/" or dir)), lines = lines, height = config.height }
  end,
}

-- Creates a goals note for the current year, month, week and day.

local DIR = "Goals"

local function path(period)
  return ("%s/%s.md"):format(DIR, period)
end

local function today()
  return path(os.date("%Y-%m-%d"))
end

return {
  every = "1d",
  creates = DIR,

  run = function(g)
    for _, period in ipairs({ os.date("%Y"), os.date("%Y-%m"), os.date("%G-W%V") }) do
      g.files.create(path(period), ("# %s\n\n- [ ] \n"):format(period))
    end
    if g.files.create(today(), ("# %s\n\n- [ ] \n"):format(os.date("%A, %B %d"))) then
      g.open(today())
    end
  end,

  widget = function(g)
    local ok, body = pcall(g.files.read, today())
    return { kind = "text", title = "goals · today", body = ok and body or "no note yet" }
  end,
}

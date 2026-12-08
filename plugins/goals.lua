-- Creates a goals note for the current year, month, week and day.

local config = ...

local STAMPS = { year = "%Y", month = "%Y-%m", week = "%G-W%V", today = "%Y-%m-%d" }
local PERIODS = { "today", "week", "month", "year" }

local function path(period)
  return ("%s/%s.md"):format(config.dir, os.date(STAMPS[period]))
end

local function create(ctx, period)
  if ctx.stat(path(period)) then
    return false
  end
  local heading = period == "today" and os.date("%A, %B %d") or os.date(STAMPS[period])
  ctx.write(path(period), ("# %s\n\n- [ ] \n"):format(heading))
  return true
end

local function progress(ctx, period)
  local ok, body = pcall(ctx.read, path(period))
  local open, done = 0, 0
  for mark in (ok and body or ""):gmatch("%- %[([ xX])%][ \t]*%S") do
    if mark == " " then open = open + 1 else done = done + 1 end
  end
  if open + done == 0 then
    return "·"
  end
  return open == 0 and "✓" or "○"
end

local function opener(period)
  return function(ctx)
    create(ctx, period)
    ctx.open(path(period))
  end
end

return {
  start = function(ctx)
    for _, period in ipairs({ "year", "month", "week" }) do
      create(ctx, period)
    end
    if create(ctx, "today") then
      ctx.open(path("today"))
    end
  end,

  commands = {
    today = opener("today"),
    week = opener("week"),
    month = opener("month"),
    year = opener("year"),
  },

  activate = function(ctx, period)
    if period then
      create(ctx, period)
      ctx.open(path(period))
    end
  end,

  widget = function(ctx)
    local lines = { {}, {} }
    for i, period in ipairs(PERIODS) do
      local line = lines[(i + 1) // 2]
      if #line > 0 then
        line[#line + 1] = "  "
      end
      line[#line + 1] = { text = ("%s %-5s"):format(progress(ctx, period), period), value = period }
    end
    return { title = "goals", lines = lines }
  end,
}

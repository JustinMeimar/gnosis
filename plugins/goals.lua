-- Creates a goals note for the current year, month, week and day.

local config = settings { dir = "Goals" }

local STAMPS = { year = "%Y", month = "%Y-%m", week = "%G-W%V", today = "%Y-%m-%d" }
local PERIODS = { "today", "week", "month", "year" }

local function path(period)
  return ("%s/%s.md"):format(config.dir, os.date(STAMPS[period]))
end

local function create(g, period)
  local heading = period == "today" and os.date("%A, %B %d") or os.date(STAMPS[period])
  return g.files.create(path(period), ("# %s\n\n- [ ] \n"):format(heading))
end

local function progress(g, period)
  local ok, body = pcall(g.files.read, path(period))
  local open, done = 0, 0
  for mark in (ok and body or ""):gmatch("%- %[([ xX])%][ \t]*%S") do
    if mark == " " then open = open + 1 else done = done + 1 end
  end
  if open + done == 0 then
    return "·"
  end
  return open == 0 and "✓" or "○"
end

local function opener(period, help)
  return {
    help = help,
    run = function(g)
      create(g, period)
      g.open(path(period))
    end,
  }
end

return {
  every = "1d",
  creates = config.dir,

  run = function(g)
    for _, period in ipairs({ "year", "month", "week" }) do
      create(g, period)
    end
    if create(g, "today") then
      g.open(path("today"))
    end
  end,

  commands = {
    today = opener("today", "open today's goals"),
    week = opener("week", "open this week's goals"),
    month = opener("month", "open this month's goals"),
    year = opener("year", "open this year's goals"),
  },

  activate = function(g, period)
    if period then
      create(g, period)
      g.open(path(period))
    end
  end,

  widget = function(g)
    local lines = { {}, {} }
    for i, period in ipairs(PERIODS) do
      local line = lines[(i + 1) // 2]
      if #line > 0 then
        line[#line + 1] = "  "
      end
      line[#line + 1] = { text = ("%s %-5s"):format(progress(g, period), period), value = period }
    end
    return { title = "goals", lines = lines }
  end,
}

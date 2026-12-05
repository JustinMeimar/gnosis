-- Creates a goals note for the current year, month, week and day.

local config = settings { dir = "Goals" }

local STAMPS = { year = "%Y", month = "%Y-%m", week = "%G-W%V", today = "%Y-%m-%d" }

local function path(period)
  return ("%s/%s.md"):format(config.dir, os.date(STAMPS[period]))
end

local function create(g, period)
  local heading = period == "today" and os.date("%A, %B %d") or os.date(STAMPS[period])
  return g.files.create(path(period), ("# %s\n\n- [ ] \n"):format(heading))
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

  widget = function(g)
    local ok, body = pcall(g.files.read, path("today"))
    return { kind = "text", title = "goals · today", body = ok and body or "no note yet" }
  end,
}

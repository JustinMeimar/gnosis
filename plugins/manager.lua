-- Lists every plugin; enter opens its settings, t turns it on or off.

local MARKS = { waiting = "attention", broken = "error" }

local function find(g, name)
  for _, plugin in ipairs(g.plugins.list()) do
    if plugin.name == name then
      return plugin
    end
  end
  error("no plugin named " .. tostring(name))
end

local function toggle(g, name)
  g.plugins.enable(name, find(g, name).state == "disabled")
end

return {
  activate = function(g, name)
    if name then
      g.plugins.configure(name)
    end
  end,

  commands = {
    list = {
      help = "print each plugin and its state",
      run = function(g)
        local lines = {}
        for i, plugin in ipairs(g.plugins.list()) do
          lines[i] = ("%-12s %s"):format(plugin.name, plugin.error or plugin.state)
        end
        return lines
      end,
    },
    toggle = { help = "enable or disable a plugin <name>", key = "t", run = toggle },
    configure = {
      help = "edit a plugin's settings <name>",
      run = function(g, name)
        g.plugins.configure(find(g, name).name)
      end,
    },
  },

  widget = function(g)
    local items = {}
    for i, plugin in ipairs(g.plugins.list()) do
      items[i] = {
        text = plugin.state == "disabled" and plugin.name .. "  off" or plugin.name,
        value = plugin.name,
        mark = MARKS[plugin.state],
      }
    end
    return { kind = "list", title = "plugins", items = items }
  end,
}

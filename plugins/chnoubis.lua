-- The Chnoubis gem: a lion-headed serpent crowned with rays, between moon and star.

local SEAL = [[
         🬭🬭▄🬋🬋🬩🬋🬋🬩▄🬭🬏         
      🬭🬍🬡🬏 🬨🬓 █🬏🬵▛ 🬵🬂🬊🬩🬏      
    ▗🬅🬞🬏🬁🬬🬩▟█🬝🬎🬎🬬🬺█🬲🬭🬹🬃🬂🬪🬏    
   🬘🬀 🬁🬊🬴█▛🬀🬞▄🬚🬩🬹🬱🬊█🬳🬭🬭🬏 🬊🬱   
  🬘  🬁🬎🬴🬸▛▐🬥🬨▜🬛🬱🬺█🬲▐🬺🬂🬀   🬉🬱  
 🬦🬄   ▄🬹█🬺🬁🬸🬲🬴🬸█🬑███🬝🬎🬎🬃   🬨🬓 
 🬷     🬭▟🬙🬺🬯🬨▌🬨████🬕🬎🬪🬏     █ 
 ▌     🬂 🬵🬝🬸🬪██🬸█🬝🬂🬎🬓       🬨 
 ▌  🬞🬭▄🬏 🬂▐🬡🬸█🬟█🬝🬀  🬦🬱🬭🬹    ▐▌
 ▌  ▐🬳    🬫🬇█▌🬷█▘  🬞🬹▌🬀🬰🬵🬃  ▐▌
 ▌  🬁▀▀▀  ▌🬋█▚█🬕    🬇🬌🬂🬬▖   ▐▌
 🬲        ▙🬸█🬉█🬭🬵🬚🬹🬹🬭🬏      ▟ 
 🬉▖  🬞🬹🬴🬸▙▐▝█🬘███🬎🬬█🬕█🬚    🬦🬕 
  🬨🬏 ▐🬴🬲▐█🬲▙🬘█🬴█🬭🬭🬵🬍▀█▌   🬞🬝  
   🬧🬏 🬊🬬████🬎🬬█▟🬭▙▟🬹█▛   🬞🬝🬀  
    🬊🬱     🬊🬺▄ 🬂🬂🬂🬂🬂   🬞🬵🬆    
      🬊🬢🬭           🬞🬭🬚🬆      
         🬂▀🬋🬩▄▄▄🬹🬋🬍▀🬂         
]]

local lines = {}
for line in SEAL:gmatch("[^\n]+") do
  lines[#lines + 1] = line
end

return {
  widget = function()
    return { title = "chnoubis", lines = lines }
  end,
}

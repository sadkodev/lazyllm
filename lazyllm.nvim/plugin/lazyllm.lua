print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: top of file')

if vim.g.lazyllm_loaded then
    print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: already loaded, returning')
    return
end
vim.g.lazyllm_loaded = true
print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: set loaded flag')

local function start()
    print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: start() called')
    local lazyllm = require("lazyllm")
    print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: require("lazyllm") OK')
    lazyllm.setup({})
    print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: setup() done')
end

vim.api.nvim_create_user_command("LazyLLMStart", function()
    print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: :LazyLLMStart command executed')
    start()
end, {})

-- Auto-start if agent socket exists
vim.api.nvim_create_autocmd("VimEnter", {
    callback = function()
        local socket = "/tmp/lazyllm-nvim.sock"
        local stat = vim.uv.fs_stat(socket)
        print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: VimEnter autocmd fired, socket_stat=' .. vim.inspect(stat))
        if stat then
            print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: socket exists, calling start()')
            start()
        else
            print('[LAZYLLM-DEBUG] plugin/lazyllm.lua: socket NOT found, skipping')
        end
    end,
})

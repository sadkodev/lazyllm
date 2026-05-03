if vim.g.lazyllm_loaded then return end
vim.g.lazyllm_loaded = true

local function start()
    local lazyllm = require("lazyllm")
    lazyllm.setup({})

    -- Only register autocmds after handshake is accepted
    require("lazyllm.ipc").on_accepted(function()
        -- Check cwd matches before registering
        require("lazyllm.events").setup_autocmds(lazyllm.config)
    end)
end

vim.api.nvim_create_user_command("LazyLLMStart", function()
    start()
end, {})

-- Auto-start if agent socket exists
vim.api.nvim_create_autocmd("VimEnter", {
    callback = function()
        local socket = "/tmp/lazyllm-nvim.sock"
        if vim.uv.fs_stat(socket) then
            start()
        end
    end,
})

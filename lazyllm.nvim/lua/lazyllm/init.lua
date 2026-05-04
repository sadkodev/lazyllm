local M = {}

M.config = {
    socket_path = "/tmp/lazyllm-nvim.sock",
    debounce_ms = 100,
    hold_ms = 2000,
}

function M.setup(opts)
    if M._initialized then
        return
    end
    M._initialized = true

    M.config = vim.tbl_deep_extend("force", M.config, opts or {})
    vim.o.updatetime = M.config.hold_ms

    require("lazyllm.ipc").connect(M.config.socket_path)
    require("lazyllm.rpc").start()

    -- Register on_accepted BEFORE any async handshake can arrive
    require("lazyllm.ipc").on_accepted(function()
        print("[LAZYLLM-DEBUG] setup_autocmds triggered")
        require("lazyllm.events").setup_autocmds(M.config)
    end)
end

return M

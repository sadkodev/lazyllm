local M = {}

M.config = {
    socket_path = "/tmp/lazyllm-nvim.sock",
    debounce_ms = 100,
    hold_ms = 2000,
}

M._initialized = false
M._connected = false

function M.start()
    if M._connected then
        vim.notify("LazyLLM: already connected", vim.log.levels.INFO)
        return
    end

    M.config = vim.tbl_deep_extend("force", M.config, {})
    vim.o.updatetime = M.config.hold_ms

    local ipc = require("lazyllm.ipc")
    local rpc = require("lazyllm.rpc")

    rpc.reset()
    ipc.connect(M.config.socket_path)

    ipc.on_accepted(function()
        M._connected = true
        require("lazyllm.events").setup_autocmds(M.config)
        M._initialized = true
    end)
end

function M.stop()
    if not M._connected and not M._initialized then
        vim.notify("LazyLLM: not running", vim.log.levels.INFO)
        return
    end

    local ipc = require("lazyllm.ipc")
    local rpc = require("lazyllm.rpc")

    ipc.disconnect()
    rpc.reset()

    M._connected = false
    M._initialized = false

    vim.api.nvim_del_augroup_by_name("LazyLLM")
    vim.notify("LazyLLM: disconnected", vim.log.levels.INFO)
end

function M.status()
    if M._connected then
        vim.notify("LazyLLM: connected", vim.log.levels.INFO)
    else
        vim.notify("LazyLLM: not connected", vim.log.levels.INFO)
    end
end

function M.setup(opts)
    M.config = vim.tbl_deep_extend("force", M.config, opts or {})
end

return M

local M = {}

M.config = {
    socket_path = vim.fn.stdpath("run") .. "/lazyllm-nvim.sock",
    debounce_ms = 100,
    hold_ms = 2000,
}

function M.setup(opts)
    M.config = vim.tbl_deep_extend("force", M.config, opts or {})
    vim.o.updatetime = M.config.hold_ms

    require("lazyllm.ipc").connect(M.config.socket_path)
    require("lazyllm.rpc").start()
end

return M

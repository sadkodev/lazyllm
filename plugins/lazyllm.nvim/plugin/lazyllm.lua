if vim.g.lazyllm_loaded then return end
vim.g.lazyllm_loaded = true

vim.api.nvim_create_user_command("LazyLLM", function(opts)
    local lazyllm = require("lazyllm")
    local subcmd = (opts.args or ""):lower()

    if subcmd == "start" then
        lazyllm.start()
    elseif subcmd == "stop" then
        lazyllm.stop()
    elseif subcmd == "status" then
        lazyllm.status()
    else
        vim.notify("LazyLLM: unknown subcommand '" .. opts.args .. "'. Use: start, stop, status", vim.log.levels.WARN)
    end
end, {
    nargs = 1,
    complete = function(_, _, _)
        return { "start", "stop", "status" }
    end,
})

const base = require('./webpack.config-base')

module.exports = base(true)
// Match GitHub Pages' extensionless demo URL in the in-memory dev build.
module.exports.devServer.setupMiddlewares = middlewares => {
    middlewares.unshift((request, _response, next) => {
        request.url = request.url.replace(/^\/fork-demo(?=\?|$)/, '/fork-demo.html')
        next()
    })
    return middlewares
}

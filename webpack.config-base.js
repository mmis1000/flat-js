const HtmlWebpackPlugin = require('html-webpack-plugin')
const { VueLoaderPlugin } = require('vue-loader')
const MonacoWebpackPlugin = require('monaco-editor-webpack-plugin');
const TerserPlugin = require('terser-webpack-plugin');
const path = require('path')
const MiniCssExtractPlugin = require('mini-css-extract-plugin');

module.exports = (dev = false) => ({
    mode: dev
      ?'development'
      :'production',
    entry: {
      main: './web/index.ts',
      rust: './web/rust.ts',
      rustRepl: './web/rust-repl.ts',
      forkDemo: './web/fork-demo.ts',
    },
    module: {
      exprContextCritical: false,
      rules: [
        {
          test: /(?:coi-serviceworker|fork-isolation|fork-demo-monaco)\.js$/,
          type: 'asset/resource',
          generator: { filename: '[name][ext]' },
        },
        {
          test: /\.vue$/,
          loader: 'vue-loader'
        },
        {
          test: /\.css$/,
          use: [
            dev
              ? 'vue-style-loader'
              : MiniCssExtractPlugin.loader,
            'css-loader'
          ]
        },
        {
          test: /\.ttf$/,
          type: 'asset/resource',
        },
        {
          test: /\.wasm$/,
          type: 'asset/resource'
        },
        {
          test: /\.tsx?$/,
          use: {
            loader: 'ts-loader',
            options: {
              configFile: path.resolve(__dirname, 'web/tsconfig.json'),
              transpileOnly: dev,
              // The ES build of Monaco is only found through a real `import`
              compilerOptions: { module: 'esnext', moduleResolution: 'bundler' },
              appendTsSuffixTo: [/\.vue$/]
            },
          },
          exclude: /node_modules/
        }
      ]
    },
    resolve: {
      extensions: ['.tsx', '.ts', '.js'],
      alias: {
        'perf_hooks': false
      }
    },
    plugins: [
      new VueLoaderPlugin(),
      // The parts of Monaco import its style sheets in different orders. Their rules do not overlap.
      ...(dev ? [] : [new MiniCssExtractPlugin({ ignoreOrder: true })]),
      new HtmlWebpackPlugin({
        template: path.join(__dirname, 'web/index.html'),
        filename: 'index.html',
        chunks: ['main'],
      }),
      new HtmlWebpackPlugin({
        template: path.join(__dirname, 'web/rust.html'),
        filename: 'rust.html',
        chunks: ['rust'],
      }),
      new HtmlWebpackPlugin({
        template: path.join(__dirname, 'web/rust-repl.html'),
        filename: 'rust-repl.html',
        chunks: ['rustRepl'],
      }),
      new HtmlWebpackPlugin({
        template: path.join(__dirname, 'web/fork-demo.html'),
        filename: 'fork-demo.html',
        chunks: ['forkDemo'],
      }),
      new MonacoWebpackPlugin({
        languages: ['javascript', 'typescript']
      }),
    ],
    ...(dev 
      ? {}
      : {
        optimization: {
          splitChunks: {
            chunks: 'all',
            cacheGroups: {
              monacoCommon: {
                test: /[\\/]node_modules[\\/]monaco\-editor/,
                name: 'monaco-editor-common',
                reuseExistingChunk: true
              },
              typescript: {
                test: /[\\/]node_modules[\\/]typescript/,
                name: 'typescript',
                reuseExistingChunk: true
              }
            }
          },
          runtimeChunk: {
            name: (entrypoint) => `runtime~${entrypoint.name}`,
          },
          minimizer: [
            new TerserPlugin({
              terserOptions: {
                compress: {
                  drop_debugger: false
                }
              },
            }),
          ],
        }
      }
    ),
    cache: {
      type: 'filesystem',
      cacheDirectory: path.resolve(__dirname, '.temp_cache'),
    },
    output: {
      filename: '[name].[contenthash:8].js',
      chunkFilename: '[id].[chunkhash:8].js',
      path: path.resolve(__dirname, 'dist-web'),
      clean: true,
    },
    devtool: 'source-map',
    devServer: {
      static: {
        directory: path.join(__dirname, 'dist-web'),
      },
      compress: true,
      port: 9000,
    }
})

import App from './fork-demo.vue'
import { createApp } from 'vue'
import '../example/theme.css'
import { isolateForkPage } from './fork-browser'

isolateForkPage()
createApp(App).mount(document.getElementById('main')!)
